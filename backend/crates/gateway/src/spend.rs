//! Adds a request's cost to the key's, user's and team's `spend`, which the budget checks
//! in `auth.rs` read, and sends a budget alert when that crosses 80% or 100%. Runs in the
//! background so callers don't wait for it.

use chrono::{DateTime, Utc};
use serde_json::Value;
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

/// (prompt, completion) tokens from any provider's `usage`: OpenAI chat/embeddings, OpenAI
/// Responses/images/audio, Anthropic (cached input counted separately), or rerankers (a total).
pub fn tokens(u: &Value) -> (u64, u64) {
    let n = |k: &str| u[k].as_u64().unwrap_or(0);
    let prompt = u["prompt_tokens"].as_u64().unwrap_or_else(|| {
        n("input_tokens") + n("cache_creation_input_tokens") + n("cache_read_input_tokens")
    });
    let completion = u["completion_tokens"]
        .as_u64()
        .unwrap_or_else(|| n("output_tokens"));
    if prompt + completion == 0 {
        return (n("total_tokens"), 0);
    }
    (prompt, completion)
}

/// Add `cost_usd` to the key's, user's and team's running spend, and to the key's spend on
/// `model` (the one that answered). No-op for the master key (no `key_id`) or a zero cost.
/// Spawned so the caller doesn't wait.
pub fn record_ids(
    db: PgPool,
    key_id: Option<i64>,
    user_id: Option<i32>,
    team_id: Option<i64>,
    model: &str,
    cost_usd: f64,
) {
    if cost_usd <= 0.0 || (key_id.is_none() && user_id.is_none()) {
        return;
    }
    let model = model.to_string();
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
            // For the key's per-model budgets
            sqlx::query(
                "UPDATE api_keys SET model_spend = jsonb_set(model_spend, ARRAY[$2],
                     to_jsonb(COALESCE((model_spend->>$2)::float8, 0) + $3))
                 WHERE id = $1",
            )
            .bind(key_id)
            .bind(&model)
            .bind(cost_usd)
            .execute(&mut *tx)
            .await?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn tokens_reads_every_usage_shape() {
        let t = |u: Value| tokens(&u);
        assert_eq!(
            t(json!({ "prompt_tokens": 5, "completion_tokens": 2, "total_tokens": 7 })),
            (5, 2)
        );
        assert_eq!(t(json!({ "prompt_tokens": 5, "total_tokens": 5 })), (5, 0));
        assert_eq!(
            t(json!({ "input_tokens": 5, "output_tokens": 2, "total_tokens": 7 })),
            (5, 2)
        );
        let anthropic = json!({ "input_tokens": 5, "cache_creation_input_tokens": 10,
                                "cache_read_input_tokens": 100, "output_tokens": 2 });
        assert_eq!(t(anthropic), (115, 2));
        assert_eq!(t(json!({ "total_tokens": 40 })), (40, 0));
        assert_eq!(t(json!({ "type": "duration", "seconds": 3 })), (0, 0));
        assert_eq!(t(Value::Null), (0, 0));
    }
}
