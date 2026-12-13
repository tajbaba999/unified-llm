//! Guardrails, as in LiteLLM: named checks an admin creates, applied to a request when they're
//! on for everyone, set on its key or team, or asked for in its `guardrails` field.

use std::{borrow::Cow, sync::LazyLock};

use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::types::Json;
use utoipa::ToSchema;

use crate::{GatewayState, auth::KeyContext, error::LlmError};
use PiiEntity::*;

/// What a guardrail checks, and its settings
#[derive(Serialize, Deserialize, ToSchema, Clone, Debug)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GuardrailConfig {
    /// Personal data and secrets, found by pattern
    Pii {
        entities: Vec<PiiEntity>,
        action: Action,
    },
    /// Words or phrases (whole words, any case) and regular expressions
    Keywords {
        #[serde(default)]
        words: Vec<String>,
        #[serde(default)]
        patterns: Vec<String>,
        action: Action,
    },
    /// Asks a moderation model from the catalog (e.g. OpenAI's `omni-moderation-latest`);
    /// a flagged request is blocked
    Moderation { model: String },
}

#[derive(Serialize, Deserialize, ToSchema, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum PiiEntity {
    Email,
    Phone,
    CreditCard,
    /// US Social Security number
    Ssn,
    IpAddress,
    /// API keys, tokens and private keys
    Secret,
}

/// `mask` replaces what's found (`[EMAIL]`) and sends the request on; `block` refuses it
#[derive(Serialize, Deserialize, ToSchema, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Mask,
    Block,
}

impl GuardrailConfig {
    /// Checked when an admin saves it
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::Pii { entities, .. } if entities.is_empty() => {
                Err("Pick at least one kind of personal data".into())
            }
            Self::Keywords {
                words, patterns, ..
            } => {
                if words.iter().any(|w| w.trim().is_empty()) {
                    return Err("A blocked word can't be blank".into());
                }
                if words.is_empty() && patterns.is_empty() {
                    return Err("Add at least one word or pattern".into());
                }
                rules(self).map(|_| ())
            }
            Self::Moderation { model } if model.trim().is_empty() => {
                Err("Pick the moderation model".into())
            }
            _ => Ok(()),
        }
    }
}

/// Applies the guardrails that are on for everyone, set on the key or its team, or asked for
/// by the request. Masking changes `req`; a block, or a check that couldn't run, is an error.
pub(crate) async fn apply(
    state: &GatewayState,
    req: &mut Value,
    key: &KeyContext,
) -> Result<(), LlmError> {
    let asked = requested(req)?;
    let names = [key.guardrails.as_slice(), &asked].concat();
    // ponytail: one small query per request; cache the table if it ever shows in latency
    let rows: Vec<(String, Json<GuardrailConfig>)> = sqlx::query_as(
        "SELECT name, config FROM guardrails WHERE default_on OR name = ANY($1) ORDER BY name",
    )
    .bind(&names)
    .fetch_all(&state.db)
    .await
    .map_err(LlmError::internal)?;
    if let Some(missing) = asked.iter().find(|a| !rows.iter().any(|(n, _)| n == *a)) {
        return Err(LlmError::invalid_request(format!(
            "There's no guardrail named `{missing}`"
        )));
    }
    if rows.is_empty() {
        return Ok(());
    }
    let guards: Vec<_> = rows.into_iter().map(|(n, c)| (n, c.0)).collect();
    let model = req["model"].as_str().unwrap_or_default().to_string();
    let result = run(&guards, req, |m, texts| state.llm.moderate(m, texts, key)).await;
    if let Err(e) = &result {
        state.llm.refused(key, &model, e.status);
    }
    result
}

/// Request fields holding text that people or apps wrote, across every API's request format
const TEXT_FIELDS: &[&str] = &[
    "content",
    "text",
    "input",
    "prompt",
    "system",
    "instructions",
    "query",
    "documents",
    "output",
];

/// Calls `f` on each text in a request (not on model names, ids, image URLs or file data)
fn each_text(v: &mut Value, is_text: bool, f: &mut dyn FnMut(&mut String)) {
    match v {
        Value::String(s) if is_text => f(s),
        Value::Array(items) => items.iter_mut().for_each(|i| each_text(i, is_text, f)),
        Value::Object(fields) => fields
            .iter_mut()
            .for_each(|(k, v)| each_text(v, TEXT_FIELDS.contains(&k.as_str()), f)),
        _ => {}
    }
}

#[derive(Clone)]
struct Rule {
    re: Regex,
    /// Replaces a match when masking
    label: &'static str,
    /// What a block says was found
    what: &'static str,
    /// A second look at each match
    check: fn(&str) -> bool,
}

fn any(_: &str) -> bool {
    true
}

/// 13 to 19 digits that pass the Luhn checksum
fn card(s: &str) -> bool {
    let digits: Vec<u32> = s.chars().filter_map(|c| c.to_digit(10)).collect();
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(i, &d)| match (i % 2, d * 2) {
            (0, _) => d,
            (_, x) if x > 9 => x - 9,
            (_, x) => x,
        })
        .sum();
    (13..=19).contains(&digits.len()) && sum.is_multiple_of(10)
}

fn phone(s: &str) -> bool {
    (8..=15).contains(&s.chars().filter(char::is_ascii_digit).count())
}

const SECRET: &str = r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----|\b(?:sk|rk)[-_][A-Za-z0-9_-]{20,}|\bAKIA[0-9A-Z]{16}\b|\bgh[pousr]_[A-Za-z0-9]{36,}|\bxox[abprs]-[A-Za-z0-9-]{10,}|\bAIza[0-9A-Za-z_-]{35}|\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}";
const OCTET: &str = r"(?:25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)";
/// +country formats, (415) 555-0132, 415-555-0132, and 10-digit Indian mobiles
const PHONE: &str = r"\+\d{1,3}[\s.-]?(?:\(\d{1,4}\)[\s.-]?)?\d{2,5}(?:[\s.-]?\d{2,5}){1,3}|\(\d{3}\)\s?\d{3}[\s.-]\d{4}\b|\b\d{3}[.-]\d{3}[.-]\d{4}\b|\b[6-9]\d{9}\b";

/// In this order, so a card number isn't also taken for a phone number
static PII: LazyLock<Vec<(PiiEntity, Rule)>> = LazyLock::new(|| {
    let rule = |re: &str, label, what, check: fn(&str) -> bool| Rule {
        re: Regex::new(re).expect("a built-in pattern"),
        label,
        what,
        check,
    };
    let ip = format!(r"\b(?:{OCTET}\.){{3}}{OCTET}\b");
    vec![
        (
            Secret,
            rule(
                SECRET,
                "[SECRET]",
                "a secret (API key, token or private key)",
                any,
            ),
        ),
        (
            CreditCard,
            rule(
                r"\b(?:\d[ -]?){12,18}\d\b",
                "[CREDIT_CARD]",
                "a card number",
                card,
            ),
        ),
        (
            Ssn,
            rule(
                r"\b\d{3}-\d{2}-\d{4}\b",
                "[SSN]",
                "a Social Security number",
                any,
            ),
        ),
        (
            Email,
            rule(
                r"[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}",
                "[EMAIL]",
                "an email address",
                any,
            ),
        ),
        (IpAddress, rule(&ip, "[IP_ADDRESS]", "an IP address", any)),
        (Phone, rule(PHONE, "[PHONE]", "a phone number", phone)),
    ]
});

fn rules(config: &GuardrailConfig) -> Result<Vec<Rule>, String> {
    let keyword = |re| Rule {
        re,
        label: "[REDACTED]",
        what: "a blocked word or pattern",
        check: any,
    };
    match config {
        GuardrailConfig::Pii { entities, .. } => Ok(PII
            .iter()
            .filter(|(e, _)| entities.contains(e))
            .map(|(_, r)| r.clone())
            .collect()),
        GuardrailConfig::Keywords {
            words, patterns, ..
        } => {
            let mut rules = vec![];
            // Whole words in any case; a phrase matches with any spacing
            let word_char = |c: char| c.is_alphanumeric() || c == '_';
            let words: Vec<String> = words
                .iter()
                .map(|w| {
                    let w = w.trim();
                    let body = w.split_whitespace().map(regex::escape).collect::<Vec<_>>();
                    let edge = |yes| if yes { r"\b" } else { "" };
                    format!(
                        "{}{}{}",
                        edge(w.starts_with(word_char)),
                        body.join(r"\s+"),
                        edge(w.ends_with(word_char))
                    )
                })
                .collect();
            if !words.is_empty() {
                let re = Regex::new(&format!("(?i)(?:{})", words.join("|")));
                rules.push(keyword(re.map_err(|e| e.to_string())?));
            }
            for p in patterns {
                let re = Regex::new(p)
                    .map_err(|e| format!("`{p}` isn't a valid regular expression: {e}"))?;
                rules.push(keyword(re));
            }
            Ok(rules)
        }
        GuardrailConfig::Moderation { .. } => Ok(vec![]),
    }
}

/// Masks every match, or says what a block found
fn screen(rules: &[Rule], action: Action, req: &mut Value) -> Result<(), &'static str> {
    let mut found = None;
    each_text(req, false, &mut |text| {
        for r in rules {
            match action {
                Action::Block => {
                    if found.is_none() && r.re.find_iter(text).any(|m| (r.check)(m.as_str())) {
                        found = Some(r.what);
                    }
                }
                Action::Mask => {
                    let masked =
                        r.re.replace_all(text, |c: &Captures| match (r.check)(&c[0]) {
                            true => r.label.to_string(),
                            false => c[0].to_string(),
                        });
                    if let Cow::Owned(masked) = masked {
                        *text = masked;
                    }
                }
            }
        }
    });
    found.map_or(Ok(()), Err)
}

/// Guardrails the request asks for (LiteLLM's `"guardrails": ["name"]`), taken out of it:
/// providers refuse fields they don't know
fn requested(req: &mut Value) -> Result<Vec<String>, LlmError> {
    match req.as_object_mut().and_then(|r| r.remove("guardrails")) {
        None => Ok(vec![]),
        Some(names) => serde_json::from_value(names).map_err(|_| {
            LlmError::invalid_request("`guardrails` must be a list of guardrail names")
        }),
    }
}

/// What a moderation reply flagged (OpenAI's format): `Ok(None)` nothing, `Err` not a reply
fn flagged(reply: &Value) -> Result<Option<String>, ()> {
    let results = reply["results"].as_array().ok_or(())?;
    if !results.iter().any(|r| r["flagged"] == true) {
        return Ok(None);
    }
    let mut categories: Vec<&str> = results
        .iter()
        .filter_map(|r| r["categories"].as_object())
        .flatten()
        .filter(|(_, on)| **on == true)
        .map(|(k, _)| k.as_str())
        .collect();
    categories.sort_unstable();
    categories.dedup();
    Ok(Some(categories.join(", ")))
}

/// Runs `guards` on `req`. Masks and blocks go first, so a moderation model sees masked text.
async fn run<F, Fut>(
    guards: &[(String, GuardrailConfig)],
    req: &mut Value,
    moderate: F,
) -> Result<(), LlmError>
where
    F: Fn(String, Vec<String>) -> Fut,
    Fut: Future<Output = Result<Value, LlmError>>,
{
    for (name, config) in guards {
        if let GuardrailConfig::Pii { action, .. } | GuardrailConfig::Keywords { action, .. } =
            config
        {
            let rules = rules(config).map_err(LlmError::internal)?;
            screen(&rules, *action, req).map_err(|what| {
                LlmError::guardrail(name, &format!("the request contains {what}"))
            })?;
        }
    }
    for (name, config) in guards {
        let GuardrailConfig::Moderation { model } = config else {
            continue;
        };
        let mut texts = vec![];
        each_text(req, false, &mut |t| {
            if !t.trim().is_empty() {
                texts.push(t.clone())
            }
        });
        if texts.is_empty() {
            continue;
        }
        let failed = |why: &str| {
            LlmError::unavailable(format!(
                "Guardrail `{name}` couldn't check the request: {why}"
            ))
        };
        let reply = moderate(model.clone(), texts)
            .await
            .map_err(|e| failed(&e.message))?;
        match flagged(&reply) {
            Ok(None) => {}
            Ok(Some(why)) if why.is_empty() => {
                return Err(LlmError::guardrail(name, "flagged by the moderation model"));
            }
            Ok(Some(why)) => return Err(LlmError::guardrail(name, &format!("flagged for {why}"))),
            Err(()) => {
                return Err(failed(
                    "the moderation model's reply wasn't a moderation result",
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use serde_json::json;

    use super::*;

    const ALL: &[PiiEntity] = &[Email, Phone, CreditCard, Ssn, IpAddress, Secret];

    fn pii(entities: &[PiiEntity], action: Action) -> GuardrailConfig {
        GuardrailConfig::Pii {
            entities: entities.to_vec(),
            action,
        }
    }

    fn words(words: &[&str], patterns: &[&str], action: Action) -> GuardrailConfig {
        GuardrailConfig::Keywords {
            words: words.iter().map(|w| w.to_string()).collect(),
            patterns: patterns.iter().map(|p| p.to_string()).collect(),
            action,
        }
    }

    /// `run` where no moderation model is reachable
    async fn check(guards: &[(&str, GuardrailConfig)], mut req: Value) -> Result<Value, LlmError> {
        let guards: Vec<_> = guards
            .iter()
            .map(|(n, c)| (n.to_string(), c.clone()))
            .collect();
        run(&guards, &mut req, |_, _| async {
            Err(LlmError::unavailable("no moderation model here"))
        })
        .await
        .map(|_| req)
    }

    fn masked(text: &str) -> String {
        let mut v = json!({ "prompt": text });
        screen(
            &rules(&pii(ALL, Action::Mask)).unwrap(),
            Action::Mask,
            &mut v,
        )
        .unwrap();
        v["prompt"].as_str().unwrap().to_string()
    }

    #[tokio::test]
    async fn masks_text_in_every_api_shape_and_nothing_else() {
        let req = json!({
            "model": "ada@example.com",
            "messages": [
                { "role": "system", "content": "Reply to ada@example.com" },
                { "role": "user", "content": [
                    { "type": "text", "text": "Call +1 415-555-0132" },
                    { "type": "image_url", "image_url": { "url": "https://x.test/ada@example.com.png" } },
                ]},
            ],
            "system": [{ "type": "text", "text": "card 4111 1111 1111 1111" }],
            "input": ["ip 10.0.0.12", { "role": "user", "content": [{ "type": "input_text", "text": "ssn 123-45-6789" }] }],
            "instructions": "key sk-proj-abcdefghijklmnopqrstuvwx",
        });
        let out = check(&[("pii", pii(ALL, Action::Mask))], req)
            .await
            .unwrap();
        assert_eq!(out["model"], "ada@example.com");
        assert_eq!(out["messages"][0]["content"], "Reply to [EMAIL]");
        assert_eq!(out["messages"][1]["content"][0]["text"], "Call [PHONE]");
        let url = &out["messages"][1]["content"][1]["image_url"]["url"];
        assert_eq!(url, "https://x.test/ada@example.com.png");
        assert_eq!(out["system"][0]["text"], "card [CREDIT_CARD]");
        assert_eq!(out["input"][0], "ip [IP_ADDRESS]");
        assert_eq!(out["input"][1]["content"][0]["text"], "ssn [SSN]");
        assert_eq!(out["instructions"], "key [SECRET]");
    }

    #[test]
    fn finds_personal_data_but_not_lookalikes() {
        assert_eq!(
            masked("mail Ada.L+ai@mail.example.co.uk now"),
            "mail [EMAIL] now"
        );
        assert_eq!(
            masked("(415) 555-0132, 415.555.0132, +91 98765 43210, +44 20 7946 0958, 9876543210"),
            "[PHONE], [PHONE], [PHONE], [PHONE], [PHONE]"
        );
        assert_eq!(masked("5500-0000-0000-0004"), "[CREDIT_CARD]");
        let github = format!("ghp_{}", "a".repeat(36));
        assert_eq!(
            masked(&format!("AKIAIOSFODNN7EXAMPLE {github}")),
            "[SECRET] [SECRET]"
        );
        let pem = "-----BEGIN RSA PRIVATE KEY-----\nMIIE\n-----END RSA PRIVATE KEY-----";
        assert_eq!(masked(pem), "[SECRET]");
        for same in [
            "4111 1111 1111 1112",
            "released 2024-12-13",
            "at 1734048000",
            "version 3.2",
            "order 12345",
            "x + 1 = 2",
        ] {
            assert_eq!(masked(same), same);
        }
    }

    #[tokio::test]
    async fn block_says_what_was_found_but_not_the_value() {
        let only_email = || pii(&[Email], Action::Block);
        let req = json!({ "messages": [{ "role": "user", "content": "I'm ada@example.com" }] });
        let err = check(&[("no-pii", only_email())], req).await.unwrap_err();
        assert_eq!(
            (err.status.as_u16(), err.code),
            (400, Some("guardrail_violation"))
        );
        assert!(err.message.contains("no-pii") && err.message.contains("an email address"));
        assert!(!err.message.contains("ada@"), "{}", err.message);
        // Only the chosen kinds of data
        let phone = json!({ "prompt": "call 415-555-0132" });
        assert!(check(&[("no-pii", only_email())], phone).await.is_ok());
    }

    #[tokio::test]
    async fn words_match_whole_words_in_any_case_and_patterns() {
        let g = words(
            &["ass", "Project Falcon", "c++"],
            &[r"\bTICKET-\d+"],
            Action::Block,
        );
        for (text, blocked) in [
            ("a class act", false),
            ("about PROJECT   falcon", true),
            ("I like c++.", true),
            ("see TICKET-42", true),
        ] {
            let r = check(&[("words", g.clone())], json!({ "prompt": text })).await;
            assert_eq!(r.is_err(), blocked, "{text}");
        }
        let g = words(&["falcon"], &[], Action::Mask);
        let out = check(&[("words", g)], json!({ "prompt": "the Falcon plan" })).await;
        assert_eq!(out.unwrap()["prompt"], "the [REDACTED] plan");
    }

    #[tokio::test]
    async fn moderation_sees_masked_text_and_blocks_what_it_flags() {
        let guards = vec![
            (
                "mod".to_string(),
                GuardrailConfig::Moderation {
                    model: "omni".into(),
                },
            ),
            ("pii".to_string(), pii(ALL, Action::Mask)),
        ];
        let moderate = |reply: Value| {
            let seen = Arc::new(Mutex::new(vec![]));
            let log = seen.clone();
            let f = move |model: String, texts: Vec<String>| {
                log.lock().unwrap().push((model, texts));
                let reply = reply.clone();
                async move { Ok(reply) }
            };
            (seen, f)
        };
        let req = || json!({ "messages": [{ "role": "user", "content": "mail ada@example.com" }] });

        let flagged = json!({ "results": [{ "flagged": true, "categories": { "violence": true, "hate": false } }] });
        let (seen, f) = moderate(flagged);
        let err = run(&guards, &mut req(), f).await.unwrap_err();
        assert_eq!(err.status.as_u16(), 400);
        assert!(
            err.message.contains("violence") && !err.message.contains("hate"),
            "{}",
            err.message
        );
        let expected = ("omni".to_string(), vec!["mail [EMAIL]".to_string()]);
        assert_eq!(*seen.lock().unwrap(), vec![expected]);

        let (_, f) = moderate(json!({ "results": [{ "flagged": false }] }));
        assert!(run(&guards, &mut req(), f).await.is_ok());
        // An answer it can't read, or none at all: refused, not let through
        let (_, f) = moderate(json!({ "error": "?" }));
        assert_eq!(
            run(&guards, &mut req(), f)
                .await
                .unwrap_err()
                .status
                .as_u16(),
            503
        );
        let err = check(&[("mod", guards[0].1.clone())], req())
            .await
            .unwrap_err();
        assert!(
            err.status.as_u16() == 503 && err.message.contains("`mod`"),
            "{}",
            err.message
        );
        // Nothing to read (an image only): no call
        let (seen, f) = moderate(json!({}));
        let mut images = json!({ "messages": [{ "role": "user", "content": [{ "type": "image_url", "image_url": { "url": "data:," } }] }] });
        assert!(run(&guards, &mut images, f).await.is_ok());
        assert!(seen.lock().unwrap().is_empty());
    }

    #[test]
    fn requests_name_extra_guardrails_and_the_field_is_taken_out() {
        let mut req = json!({ "model": "m", "guardrails": ["a", "b"] });
        assert_eq!(requested(&mut req).unwrap(), ["a", "b"]);
        assert!(req.get("guardrails").is_none());
        assert!(requested(&mut json!({ "guardrails": "a" })).is_err());
        assert!(requested(&mut json!({ "model": "m" })).unwrap().is_empty());
    }

    #[test]
    fn settings_are_checked_when_saved() {
        let config: GuardrailConfig = serde_json::from_value(
            json!({ "kind": "pii", "entities": ["email", "credit_card"], "action": "mask" }),
        )
        .unwrap();
        assert!(config.validate().is_ok());
        assert!(pii(&[], Action::Mask).validate().is_err());
        assert!(words(&[], &[], Action::Block).validate().is_err());
        assert!(words(&["  "], &[], Action::Block).validate().is_err());
        let bad = words(&[], &["(unclosed"], Action::Block)
            .validate()
            .unwrap_err();
        assert!(bad.contains("(unclosed"), "{bad}");
        let blank = GuardrailConfig::Moderation { model: " ".into() };
        assert!(blank.validate().is_err());
    }

    #[test]
    fn reads_moderation_replies() {
        let clean = json!({ "results": [{ "flagged": false }, { "flagged": false }] });
        assert_eq!(flagged(&clean), Ok(None));
        let two = json!({ "results": [
            { "flagged": true, "categories": { "violence": true, "self-harm": false } },
            { "flagged": true, "categories": { "harassment": true, "violence": true } },
        ]});
        assert_eq!(flagged(&two), Ok(Some("harassment, violence".into())));
        assert_eq!(flagged(&json!({})), Err(()));
    }
}
