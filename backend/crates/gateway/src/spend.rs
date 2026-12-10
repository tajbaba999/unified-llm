//! Adds a request's cost to the key's, user's and team's `spend`, which the budget checks
//! in `auth.rs` read. Runs in the background so callers don't wait for it.

use sqlx::PgPool;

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
            sqlx::query("UPDATE api_keys SET spend = spend + $2 WHERE id = $1")
                .bind(key_id)
                .bind(cost_usd)
                .execute(&mut *tx)
                .await?;
            if let Some(id) = user_id {
                sqlx::query("UPDATE users SET spend = spend + $2 WHERE id = $1")
                    .bind(id)
                    .bind(cost_usd)
                    .execute(&mut *tx)
                    .await?;
            }
            if let Some(id) = team_id {
                sqlx::query("UPDATE teams SET spend = spend + $2 WHERE id = $1")
                    .bind(id)
                    .bind(cost_usd)
                    .execute(&mut *tx)
                    .await?;
            }
            tx.commit().await
        }
        .await;
        if let Err(e) = result {
            tracing::error!("recording spend failed: {e}");
        }
    });
}
