//! Slack alerts when a key's, user's or team's spend crosses 80% and 100% of its budget.
//! On when `ALERT_WEBHOOK_URL` is a Slack incoming webhook; every alert is also logged.
//!
//! Each crossing alerts once, with no state to keep: spend only rises until a budget reset
//! or a raised budget brings it back under, which re-arms it. Safe with several instances,
//! since every spend update sees its own before and after.

use std::{sync::LazyLock, time::Duration};

use chrono::{DateTime, Utc};
use serde_json::json;

static WEBHOOK: LazyLock<Option<String>> = LazyLock::new(|| {
    std::env::var("ALERT_WEBHOOK_URL")
        .ok()
        .filter(|u| !u.trim().is_empty())
});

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
    let Some(url) = WEBHOOK.clone() else {
        return;
    };
    tokio::spawn(async move {
        if let Err(e) = post(&url, &text).await {
            tracing::warn!("Sending the budget alert failed: {e}");
        }
    });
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
