//! Adds a request's cost to the key's, user's and team's `spend`, which the budget checks
//! in `auth.rs` read, and sends a budget alert when that crosses 80% or 100%. Runs in the
//! background so callers don't wait for it.

use chrono::{DateTime, Utc};
use sqlx::PgPool;

use crate::alerts;

/// After the update: spend, max_budget, display name, budget_reset_at
type Updated = (f64, Option<f64>, String, Option<DateTime<Utc>>);

/// LiteLLM-style cost: tokens × per-token price. The catalog stores prices per 1M tokens.
pub fn cost(
    input_cost_per_mtok: Option<f64>,
    output_cost_per_mtok: Option<f64>,
    prompt_tokens: u64,
    completion_tokens: u64,
) -> f64 {
    let input = input_cost_per_mtok.unwrap_or(0.0) * prompt_tokens as f64;
    let output = output_cost_per_mtok.unwrap_or(0.0) * completion_tokens as f64;
    (input + output) / 1_000_000.0
}

/// Add `cost_usd` to the key's, user's and team's running spend. No-op for the master key
/// (no `key_id`) or a zero cost. Spawned so the caller doesn't wait.
pub fn record_ids(
    db: PgPool,
    key_id: Option<i64>,
    user_id: Option<i32>,
    team_id: Option<i64>,
    cost_usd: f64,
) {
    if cost_usd <= 0.0 || key_id.is_none() {
        return;
    }
    tokio::spawn(async move {
        let result = async {
            let mut tx = db.begin().await?;
            let mut updated = Vec::new();
            for (what, sql, id) in [
                (
                    "Key",
                    "UPDATE api_keys SET spend = spend + $2 WHERE id = $1
                     RETURNING spend, max_budget, name, budget_reset_at",
                    key_id,
                ),
                (
                    "User",
                    "UPDATE users SET spend = spend + $2 WHERE id = $1
                     RETURNING spend, max_budget, email, budget_reset_at",
                    user_id.map(i64::from),
                ),
                (
                    "Team",
                    "UPDATE teams SET spend = spend + $2 WHERE id = $1
                     RETURNING spend, max_budget, name, budget_reset_at",
                    team_id,
                ),
            ] {
                let Some(id) = id else { continue };
                let row = sqlx::query_as::<_, Updated>(sql)
                    .bind(id)
                    .bind(cost_usd)
                    .fetch_optional(&mut *tx)
                    .await?;
                updated.extend(row.map(|row| (what, row)));
            }
            tx.commit().await?;
            Ok::<_, sqlx::Error>(updated)
        }
        .await;

        match result {
            // Only after the commit, so a rolled-back update never alerts
            Ok(updated) => {
                for (what, (spend, max, name, resets_at)) in updated {
                    if let Some(level) = alerts::crossed(spend - cost_usd, spend, max) {
                        let budget = alerts::Budget {
                            what,
                            name: &name,
                            spend,
                            max: max.unwrap_or_default(),
                            resets_at,
                        };
                        alerts::notify(level, budget);
                    }
                }
            }
            Err(e) => tracing::error!("recording spend failed: {e}"),
        }
    });
}
