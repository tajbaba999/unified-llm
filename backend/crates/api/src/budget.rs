//! Budgets that reset: a key, user or team with a `budget_duration` gets its `spend` zeroed
//! every period. Durations are stored as Postgres interval text (`30 days`) so SQL can use them.

use std::time::Duration;

use sqlx::PgPool;
use ullm_core::error::{AppError, AppResult};

/// `30d` / `24h` / `1mo` / `7 days` -> `30 days` (valid Postgres interval text).
/// `""` stays `""` (= never reset). `None` = not a duration.
fn normalize(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() {
        return Some(String::new());
    }
    let split = s.find(|c: char| !c.is_ascii_digit())?;
    let n: u32 = s[..split].parse().ok().filter(|&n| n > 0)?;
    let unit = match s[split..].trim() {
        "s" | "sec" | "second" | "seconds" => "second",
        "m" | "min" | "minute" | "minutes" => "minute",
        "h" | "hour" | "hours" => "hour",
        "d" | "day" | "days" => "day",
        "w" | "week" | "weeks" => "week",
        "mo" | "month" | "months" => "month",
        _ => return None,
    };
    Some(format!("{n} {unit}{}", if n == 1 { "" } else { "s" }))
}

/// Validates a request's `budget_duration`. `None` = leave as is; `Some("")` = never reset.
pub fn parse(input: Option<&str>) -> AppResult<Option<String>> {
    input
        .map(|s| {
            normalize(s).ok_or_else(|| {
                AppError::BadRequest(format!(
                    "budget_duration `{s}` isn't valid: use e.g. 30d, 7d, 24h or 1mo"
                ))
            })
        })
        .transpose()
}

/// SET-list SQL for an UPDATE whose `$n` holds `parse`'s output. Restarts the reset clock only
/// when the duration actually changes, so saving other fields doesn't push the reset back.
pub fn set_sql(n: u8) -> String {
    format!(
        "budget_duration = CASE WHEN ${n}::text IS NULL THEN budget_duration ELSE NULLIF(${n}, '') END,
         budget_reset_at = CASE WHEN ${n}::text IS NULL OR NULLIF(${n}, '') IS NOT DISTINCT FROM budget_duration
                                THEN budget_reset_at ELSE now() + NULLIF(${n}, '')::interval END"
    )
}

/// Every minute, zero the spend of keys, users and teams whose period has ended.
/// Idempotent, so it's safe with several API instances running it.
pub fn spawn_resets(db: PgPool) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(60));
        loop {
            tick.tick().await;
            for (table, extra) in [
                ("api_keys", ", model_spend = '{}'"),
                ("users", ""),
                ("teams", ""),
            ] {
                let sql = format!(
                    "UPDATE {table} SET spend = 0{extra},
                         budget_reset_at = now() + budget_duration::interval
                     WHERE budget_reset_at <= now()"
                );
                if let Err(e) = sqlx::query(&sql).execute(&db).await {
                    tracing::warn!("budget reset on {table} failed: {e}");
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::normalize;

    #[test]
    fn normalizes_durations() {
        assert_eq!(normalize("30d").as_deref(), Some("30 days"));
        assert_eq!(normalize("1mo").as_deref(), Some("1 month"));
        assert_eq!(normalize("24h").as_deref(), Some("24 hours"));
        assert_eq!(normalize(" 7 days ").as_deref(), Some("7 days"));
        assert_eq!(normalize("1 week").as_deref(), Some("1 week"));
        assert_eq!(normalize("").as_deref(), Some(""));
        for bad in ["30", "d", "0d", "-1d", "30x", "1.5d", "mo1"] {
            assert_eq!(normalize(bad), None, "{bad} should be rejected");
        }
    }
}
