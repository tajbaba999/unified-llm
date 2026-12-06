use std::time::Duration;

use axum::http::{HeaderMap, header};
use sqlx::PgPool;
use ullm_core::{
    error::AppResult,
    tokens::{random_token, sha256_hex},
};

pub const COOKIE_NAME: &str = "ullm_session";
const TTL_HOURS: i32 = 12;


pub async fn create(db: &PgPool, user_id: i32) -> AppResult<String> {
     let token = random_token();
    sqlx::query(
        "INSERT INTO sessions (token_hash, user_id, expires_at)
         VALUES ($1, $2, now() + make_interval(hours => $3))",
    )
    .bind(sha256_hex(&token))
    .bind(user_id)
    .bind(TTL_HOURS)
    .execute(db)
    .await?;
    Ok(token)
}

pub async fn delete(db: &PgPool, token: &str) -> AppResult<()> {
    sqlx::query("DELETE FROM sessions WHERE token_hash = $1")
        .bind(sha256_hex(token))
        .execute(db)
        .await?;
    Ok(())
}

pub fn cookie(token: &str, secure: bool) -> String {
    format!(
        "{COOKIE_NAME}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}{}",
        TTL_HOURS * 3600,
        if secure { "; Secure" } else { "" }
    )
}

pub fn clear_cookie(secure: bool) -> String {
    format!(
        "{COOKIE_NAME}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{}",
        if secure { "; Secure" } else { "" }
    )
}

pub fn token_from(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|c| c.trim().strip_prefix(COOKIE_NAME)?.strip_prefix('='))
}

/// Deletes expired sessions every hour.
pub fn spawn_cleanup(db: PgPool) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(3600));
        loop {
            tick.tick().await;
            if let Err(e) = sqlx::query("DELETE FROM sessions WHERE expires_at <= now()")
                .execute(&db)
                .await
            {
                tracing::warn!("session cleanup failed: {e}");
            }
        }
    });
}