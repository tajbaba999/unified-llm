//! Slack and/or email alerts when a key's, user's or team's spend crosses 80% and 100% of its
//! budget. Slack is on when `ALERT_WEBHOOK_URL` is a Slack incoming webhook; email is on when
//! `ALERT_EMAIL_TO` and `RESEND_API_KEY` are set (sent via Resend's HTTP API). Every alert is
//! also logged.
//!
//! Each crossing alerts once, with no state to keep: spend only rises until a budget reset
//! or a raised budget brings it back under, which re-arms it. Safe with several instances,
//! since every spend update sees its own before and after.

use std::{sync::LazyLock, time::Duration};

use chrono::{DateTime, Utc};
use serde_json::json;

fn env_nonempty(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

static WEBHOOK: LazyLock<Option<String>> = LazyLock::new(|| env_nonempty("ALERT_WEBHOOK_URL"));

/// Email channel, on when `ALERT_EMAIL_TO` and `RESEND_API_KEY` are set
static EMAIL: LazyLock<Option<Email>> = LazyLock::new(|| {
    Some(Email {
        to: env_nonempty("ALERT_EMAIL_TO")?,
        api_key: env_nonempty("RESEND_API_KEY")?,
        from: env_nonempty("ALERT_EMAIL_FROM")
            .unwrap_or_else(|| "Unified LLM <onboarding@resend.dev>".into()),
    })
});

#[derive(Clone)]
struct Email {
    to: String,
    from: String,
    api_key: String,
}

const WARN_AT: f64 = 0.8;

#[derive(Debug, PartialEq)]
pub enum Level {
    Warning,
    Exceeded,
}

/// The threshold a spend update crossed, if any (the higher one if it jumped both).
pub fn crossed(before: f64, after: f64, max: Option<f64>) -> Option<Level> {
    let max = max.filter(|&m| m > 0.0)?;
    if before < max && after >= max {
        Some(Level::Exceeded)
    } else if before < WARN_AT * max && after >= WARN_AT * max {
        Some(Level::Warning)
    } else {
        None
    }
}

pub struct Budget<'a> {
    /// "Key", "User" or "Team"
    pub what: &'a str,
    pub name: &'a str,
    pub spend: f64,
    pub max: f64,
    pub resets_at: Option<DateTime<Utc>>,
}

fn message(level: &Level, b: &Budget<'_>) -> String {
    // Names are user-chosen: escape them so one can't be `<!channel>` and ping everyone
    let name = b
        .name
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let resets = |fmt: fn(String) -> String| {
        b.resets_at
            .map(|t| fmt(t.format("%b %-d").to_string()))
            .unwrap_or_default()
    };
    match level {
        Level::Warning => format!(
            ":warning: {} *{name}* has used {}% of its budget: ${:.2} of ${:.2}{}.",
            b.what,
            (b.spend / b.max * 100.0).floor(),
            b.spend,
            b.max,
            resets(|day| format!(" (resets {day})")),
        ),
        Level::Exceeded => format!(
            ":no_entry: {} *{name}* is over its budget: ${:.2} of ${:.2}. Its requests are \
             blocked until the budget is raised{}.",
            b.what,
            b.spend,
            b.max,
            resets(|day| format!(" or it resets on {day}")),
        ),
    }
}

/// Logs the alert and, when a webhook is set, posts it in the background.
pub fn notify(level: Level, b: Budget<'_>) {
    let text = message(&level, &b);
    tracing::warn!("Budget alert: {text}");
    if let Some(url) = WEBHOOK.clone() {
        let text = text.clone();
        tokio::spawn(async move {
            if let Err(e) = post(&url, &text).await {
                tracing::warn!("Sending the Slack budget alert failed: {e}");
            }
        });
    }
    if let Some(email) = EMAIL.clone() {
        let subject = match level {
            Level::Warning => "Budget warning",
            Level::Exceeded => "Budget exceeded",
        };
        let body = plain(&text);
        tokio::spawn(async move {
            if let Err(e) = send_email(&email, subject, &body).await {
                tracing::warn!("Sending the email budget alert failed: {e}");
            }
        });
    }
}

/// Slack's incoming-webhook format: `{"text": "..."}`
async fn post(url: &str, text: &str) -> Result<(), reqwest::Error> {
    reqwest::Client::new()
        .post(url)
        .timeout(Duration::from_secs(10))
        .json(&json!({ "text": text }))
        .send()
        .await?
        .error_for_status()?;
    Ok(())
}

const RESEND_URL: &str = "https://api.resend.com/emails";

/// Slack markup -> plain text for email: drop the leading `:emoji:` and `*bold*` markers.
fn plain(text: &str) -> String {
    let body = match text.strip_prefix(':').and_then(|r| r.split_once(": ")) {
        Some((_emoji, rest)) => rest,
        None => text,
    };
    body.replace('*', "")
}

async fn send_email(email: &Email, subject: &str, text: &str) -> Result<(), reqwest::Error> {
    send_email_to(RESEND_URL, email, subject, text).await
}

/// Resend's HTTP API: `POST /emails` with a Bearer key and `{from, to, subject, text}`.
async fn send_email_to(
    url: &str,
    email: &Email,
    subject: &str,
    text: &str,
) -> Result<(), reqwest::Error> {
    reqwest::Client::new()
        .post(url)
        .bearer_auth(&email.api_key)
        .timeout(Duration::from_secs(10))
        .json(&json!({ "from": email.from, "to": [&email.to], "subject": subject, "text": text }))
        .send()
        .await?
        .error_for_status()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alerts_once_per_crossing() {
        let max = Some(10.0);
        assert_eq!(crossed(7.0, 8.0, max), Some(Level::Warning));
        assert_eq!(crossed(8.0, 9.0, max), None, "already past 80%");
        assert_eq!(crossed(9.5, 10.0, max), Some(Level::Exceeded));
        assert_eq!(
            crossed(5.0, 12.0, max),
            Some(Level::Exceeded),
            "jumped both: the higher"
        );
        assert_eq!(crossed(10.0, 11.0, max), None, "already over");
        assert_eq!(crossed(1.0, 9.0, None), None, "no budget");
        assert_eq!(
            crossed(0.0, 1.0, Some(0.0)),
            None,
            "a zero budget blocks, never alerts"
        );
    }

    #[test]
    fn messages_read_well_and_escape_names() {
        let resets_at = "2027-01-01T00:00:00Z".parse().ok();
        let b = |spend, resets_at| Budget {
            what: "Key",
            name: "prod <!channel>",
            spend,
            max: 10.0,
            resets_at,
        };
        assert_eq!(
            message(&Level::Warning, &b(8.126, resets_at)),
            ":warning: Key *prod &lt;!channel&gt;* has used 81% of its budget: $8.13 of $10.00 (resets Jan 1)."
        );
        assert_eq!(
            message(&Level::Warning, &b(8.0, None)),
            ":warning: Key *prod &lt;!channel&gt;* has used 80% of its budget: $8.00 of $10.00."
        );
        assert_eq!(
            message(&Level::Exceeded, &b(10.04, resets_at)),
            ":no_entry: Key *prod &lt;!channel&gt;* is over its budget: $10.04 of $10.00. Its \
             requests are blocked until the budget is raised or it resets on Jan 1."
        );
    }

    #[test]
    fn plain_strips_slack_markup() {
        assert_eq!(
            plain(":warning: Key *prod* used 81% of its budget: $8.13 of $10.00."),
            "Key prod used 81% of its budget: $8.13 of $10.00."
        );
        assert_eq!(plain("no markup here"), "no markup here");
    }

    #[tokio::test]
    async fn posts_email_json_with_auth() {
        use axum::{Json, Router, http::HeaderMap, routing::post as route_post};
        let (tx, mut rx) = tokio::sync::mpsc::channel(1);
        let app = Router::new().route(
            "/emails",
            route_post(
                move |headers: HeaderMap, Json(body): Json<serde_json::Value>| async move {
                    let auth = headers
                        .get("authorization")
                        .unwrap()
                        .to_str()
                        .unwrap()
                        .to_string();
                    tx.send((auth, body)).await.unwrap();
                },
            ),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let email = Email {
            to: "ops@acme.com".into(),
            from: "alerts@acme.com".into(),
            api_key: "re_123".into(),
        };
        send_email_to(
            &format!("http://{addr}/emails"),
            &email,
            "Budget warning",
            "hi",
        )
        .await
        .unwrap();
        let (auth, body) = rx.recv().await.unwrap();
        assert_eq!(auth, "Bearer re_123");
        assert_eq!(
            body,
            json!({ "from": "alerts@acme.com", "to": ["ops@acme.com"],
                    "subject": "Budget warning", "text": "hi" })
        );
    }

    #[tokio::test]
    async fn posts_slack_json() {
        use axum::{Json, Router, routing::post as route_post};
        let (tx, mut rx) = tokio::sync::mpsc::channel(1);
        let app = Router::new().route(
            "/hook",
            route_post(move |Json(body): Json<serde_json::Value>| async move {
                tx.send(body).await.unwrap();
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        post(&format!("http://{addr}/hook"), "hello").await.unwrap();
        assert_eq!(rx.recv().await.unwrap(), json!({ "text": "hello" }));
    }
}
