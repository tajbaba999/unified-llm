//! Adds a request's cost to the key's, user's and team's `spend`, which the budget checks
//! in `auth.rs` read. Runs in the background so callers don't wait for it.

use sqlx::PgPool;

use crate::auth::KeyContext;

#[allow(dead_code)] // called by the chat endpoint once it lands
pub fn record(db: PgPool, key: &KeyContext, cost_usd: f64) {
    if cost_usd <= 0.0 || key.key_id.is_none() {
        return; // nothing to charge, or the master key
    }
    let (key_id, user_id, team_id) = (key.key_id, key.user_id, key.team_id);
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
