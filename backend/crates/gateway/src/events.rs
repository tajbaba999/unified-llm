//! One row per finished request in `request_events`. This is what the dashboard's analytics
//! read (per-key / per-model / over-time), and doubles as a LiteLLM-style spend log.
//! Written in the background so callers don't wait.

use std::time::Duration;

use serde_json::Value;
use sqlx::PgPool;

use crate::error::LlmError;

const MAX_END_USER: usize = 256;
const MAX_TAGS: usize = 10;
const MAX_TAG: usize = 64;

/// Who a request is for and how to label it, for spend by end user and by tag: OpenAI's `user`
/// (left in the request: providers use it too) and LiteLLM's `metadata.tags` (taken out, as
/// providers reject non-string metadata; `metadata` goes too if nothing else is in it).
pub fn attribution(req: &mut Value) -> Result<(Option<String>, Vec<String>), LlmError> {
    let end_user = match &req["user"] {
        Value::Null => None,
        Value::String(u) if u.chars().count() <= MAX_END_USER => {
            Some(u.clone()).filter(|u| !u.is_empty())
        }
        Value::String(_) => {
            return Err(LlmError::invalid_request(format!(
                "`user` can be at most {MAX_END_USER} characters"
            )));
        }
        _ => return Err(LlmError::invalid_request("`user` must be a string")),
    };
    // Anthropic's end-user field; it's theirs to validate, so a long one is just not used
    let end_user = end_user.or_else(|| {
        req["metadata"]["user_id"]
            .as_str()
            .filter(|u| !u.is_empty() && u.chars().count() <= MAX_END_USER)
            .map(str::to_string)
    });

    let Some(fields) = req.as_object_mut() else {
        return Ok((end_user, vec![]));
    };
    let raw = fields
        .get_mut("metadata")
        .and_then(Value::as_object_mut)
        .and_then(|meta| meta.remove("tags"));
    // `.get`, not `fields["metadata"]`: indexing a Map panics when the key is missing
    if fields
        .get("metadata")
        .and_then(Value::as_object)
        .is_some_and(|m| m.is_empty())
    {
        fields.remove("metadata");
    }
    let bad = || {
        LlmError::invalid_request(format!(
            "`metadata.tags` must be a list of up to {MAX_TAGS} non-empty strings \
             of at most {MAX_TAG} characters"
        ))
    };
    let mut tags: Vec<String> = match raw {
        None | Some(Value::Null) => vec![],
        Some(Value::Array(items)) => items
            .into_iter()
            .map(|t| match t {
                Value::String(s) if !s.is_empty() && s.chars().count() <= MAX_TAG => Some(s),
                _ => None,
            })
            .collect::<Option<_>>()
            .ok_or_else(bad)?,
        Some(_) => return Err(bad()),
    };
    if tags.len() > MAX_TAGS {
        return Err(bad());
    }
    // A repeated tag would count the request twice under it
    tags.sort();
    tags.dedup();
    Ok((end_user, tags))
}

pub struct Event<'a> {
    pub key_id: Option<i64>,
    pub user_id: Option<i32>,
    pub team_id: Option<i64>,
    pub model: &'a str,
    pub provider: &'a str,
    /// "success" or an error label like "error_502"
    pub status: &'a str,
    pub status_code: i32,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub cost_usd: f64,
    pub latency_ms: u64,
    pub streaming: bool,
    pub end_user: Option<&'a str>,
    pub tags: &'a [String],
    /// The API called, the request and reply (`null` when not kept), and what went wrong
    pub api: &'a str,
    pub request: &'a Value,
    pub response: &'a Value,
    pub error: Option<&'a str>,
}

pub fn record(db: PgPool, e: Event<'_>) {
    let model = e.model.to_string();
    let provider = e.provider.to_string();
    let status = e.status.to_string();
    let (key_id, user_id, team_id, status_code, streaming) =
        (e.key_id, e.user_id, e.team_id, e.status_code, e.streaming);
    let prompt = e.prompt_tokens as i64;
    let completion = e.completion_tokens as i64;
    let cost = e.cost_usd;
    let latency = e.latency_ms as i64;
    let end_user = e.end_user.map(str::to_string);
    let tags = e.tags.to_vec();
    let api = (!e.api.is_empty()).then(|| e.api.to_string());
    let json = |v: &Value| (!v.is_null()).then(|| sqlx::types::Json(v.clone()));
    let (request, response) = (json(e.request), json(e.response));
    let error = e.error.map(str::to_string);

    tokio::spawn(async move {
        let result = sqlx::query(
            "INSERT INTO request_events
                 (key_id, user_id, team_id, model, provider, status, status_code,
                  prompt_tokens, completion_tokens, cost_usd, latency_ms, streaming,
                  end_user, tags, api, request, response, error)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14,
                     $15, $16, $17, $18)",
        )
        .bind(key_id)
        .bind(user_id)
        .bind(team_id)
        .bind(model)
        .bind(provider)
        .bind(status)
        .bind(status_code)
        .bind(prompt)
        .bind(completion)
        .bind(cost)
        .bind(latency)
        .bind(streaming)
        .bind(end_user)
        .bind(tags)
        .bind(api)
        .bind(request)
        .bind(response)
        .bind(error)
        .execute(&db)
        .await;
        if let Err(e) = result {
            tracing::warn!("recording request event failed: {e}");
        }
    });
}

/// With `REQUEST_LOG_RETENTION_DAYS` set, deletes request rows older than that every hour.
/// Unset or 0 keeps them forever. Usage charts can't look back further than this.
pub fn spawn_cleanup(db: PgPool) {
    let raw = std::env::var("REQUEST_LOG_RETENTION_DAYS").unwrap_or_default();
    let days = match raw.trim() {
        "" | "0" => return,
        s => match s.parse::<i32>() {
            Ok(days) if days > 0 => days,
            _ => {
                tracing::warn!(
                    "REQUEST_LOG_RETENTION_DAYS={raw} isn't a number of days: keeping all request logs"
                );
                return;
            }
        },
    };
    tracing::info!("Request logs older than {days} days are deleted hourly");
    const BATCH: u64 = 10_000;
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(3600));
        loop {
            tick.tick().await;
            // In batches, so a big first cleanup doesn't hold one long-running delete
            loop {
                let result = sqlx::query(
                    "DELETE FROM request_events WHERE id IN (
                         SELECT id FROM request_events
                         WHERE created_at < now() - make_interval(days => $1) LIMIT $2)",
                )
                .bind(days)
                .bind(BATCH as i64)
                .execute(&db)
                .await;
                match result {
                    Ok(done) if done.rows_affected() == BATCH => continue,
                    Ok(_) => break,
                    Err(e) => {
                        tracing::warn!("deleting old request logs failed: {e}");
                        break;
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn takes_tags_out_and_keeps_the_rest() {
        let mut req = json!({ "model": "m", "user": "cust-42",
                              "metadata": { "tags": ["b", "a", "b"], "trace": "x" } });
        let (user, tags) = attribution(&mut req).unwrap();
        assert_eq!(user.as_deref(), Some("cust-42"));
        assert_eq!(tags, ["a", "b"], "sorted, duplicates dropped");
        assert_eq!(req["user"], "cust-42", "`user` still goes to the provider");
        assert_eq!(
            req["metadata"],
            json!({ "trace": "x" }),
            "other metadata is kept"
        );

        // `metadata` holding only tags disappears entirely
        let mut req = json!({ "model": "m", "metadata": { "tags": ["a"] } });
        attribution(&mut req).unwrap();
        assert!(req.get("metadata").is_none());

        let mut req = json!({ "model": "m" });
        assert_eq!(attribution(&mut req).unwrap(), (None, vec![]));

        // Anthropic's `metadata.user_id` counts as the end user and stays in the request
        let mut req = json!({ "model": "m", "metadata": { "user_id": "u-7" } });
        assert_eq!(attribution(&mut req).unwrap().0.as_deref(), Some("u-7"));
        assert_eq!(req["metadata"]["user_id"], "u-7");
    }

    #[test]
    fn rejects_bad_values() {
        for bad in [
            json!({ "user": 42 }),
            json!({ "user": "u".repeat(MAX_END_USER + 1) }),
            json!({ "metadata": { "tags": "a" } }),
            json!({ "metadata": { "tags": ["a", 1] } }),
            json!({ "metadata": { "tags": [""] } }),
            json!({ "metadata": { "tags": ["t".repeat(MAX_TAG + 1)] } }),
            json!({ "metadata": { "tags": (0..=MAX_TAGS).map(|i| i.to_string()).collect::<Vec<_>>() } }),
        ] {
            assert!(
                attribution(&mut bad.clone()).is_err(),
                "{bad} should be rejected"
            );
        }
    }
}
