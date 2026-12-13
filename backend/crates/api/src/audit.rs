//! Who changed what, in `audit_log`. Never put passwords, keys or tokens in `details`.

use serde_json::Value;
use sqlx::PgPool;

use crate::auth::Principal;

/// Never fails the request: the change already happened, so a failed write is only logged.
pub async fn record(db: &PgPool, p: &Principal, action: &str, target: String, details: Value) {
    record_as(db, &p.actor(), action, target, details).await;
}

/// For when nobody is signed in yet, e.g. sign-ins
pub async fn record_as(db: &PgPool, actor: &str, action: &str, target: String, details: Value) {
    // Sent as text and cast, so sqlx doesn't need its `json` feature
    let result = sqlx::query(
        "INSERT INTO audit_log (actor, action, target, details) VALUES ($1, $2, $3, $4::jsonb)",
    )
    .bind(actor)
    .bind(action)
    .bind(target)
    .bind(details.to_string())
    .execute(db)
    .await;
    if let Err(e) = result {
        tracing::error!("audit log write failed for {action}: {e}");
    }
}
