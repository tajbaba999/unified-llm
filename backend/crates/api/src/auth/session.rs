use std::time::Duration;

use axum::{
    extract::{FromRequestParts, Request, State},
    http::{HeaderMap, HeaderValue, header, request::Parts},
    middleware::Next,
    response::Response,
};
use sqlx::PgPool;
use ullm_core::{
    error::{AppError, AppResult},
    permissions::{Permission, Role},
    tokens::sha256_hex,
};

use super::random_token;
use crate::state::AppState;

pub const COOKIE_NAME: &str = "ullm_session";
const SESSION_SECS: i64 = 12 * 60 * 60;

/// The signed-in user behind a valid session cookie.
#[derive(Clone, sqlx::FromRow)]
pub struct CurrentUser {
    pub session_id: i64,
    pub id: i32,
    pub name: String,
    pub email: String,
    pub role: Role,
}

impl CurrentUser {
    pub fn can(&self, p: Permission) -> bool {
        self.role.has(p)
    }

    /// 403 unless the user's role grants `p`.
    pub fn require(&self, p: Permission) -> AppResult<()> {
        if self.can(p) {
            Ok(())
        } else {
            Err(AppError::Forbidden)
        }
    }
}

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> AppResult<Self> {
        // `require_session` already looked the user up for routes behind it
        match parts.extensions.get::<CurrentUser>() {
            Some(user) => Ok(user.clone()),
            None => lookup(&state.db, &parts.headers).await,
        }
    }
}

/// Deny by default: every route behind this layer needs a valid session, even one that
/// forgets to take `CurrentUser`. The user is kept in request extensions for the extractor.
pub async fn require_session(
    State(state): State<AppState>,
    mut req: Request,
    next: Next,
) -> AppResult<Response> {
    let user = lookup(&state.db, req.headers()).await?;
    req.extensions_mut().insert(user);
    Ok(next.run(req).await)
}

/// Unexpired session joined to an active user, or 401.
async fn lookup(db: &PgPool, headers: &HeaderMap) -> AppResult<CurrentUser> {
    let token = token_from_cookie(headers).ok_or(AppError::Unauthorized)?;
    sqlx::query_as::<_, CurrentUser>(
        "SELECT s.id AS session_id, u.id, u.name, u.email, u.role
         FROM sessions s JOIN users u ON u.id = s.user_id
         WHERE s.token_hash = $1 AND s.expires_at > now() AND u.is_active",
    )
    .bind(sha256_hex(token))
    .fetch_optional(db)
    .await?
    .ok_or(AppError::Unauthorized)
}

fn token_from_cookie(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|pair| pair.trim().strip_prefix(COOKIE_NAME)?.strip_prefix('='))
}

/// Starts a session for `user_id` and returns the token for the cookie; only its hash is stored.
pub async fn create(db: &PgPool, user_id: i32) -> AppResult<String> {
    let token = random_token();
    sqlx::query(
        "INSERT INTO sessions (token_hash, user_id, expires_at)
         VALUES ($1, $2, now() + make_interval(secs => $3))",
    )
    .bind(sha256_hex(&token))
    .bind(user_id)
    .bind(SESSION_SECS as f64)
    .execute(db)
    .await?;
    Ok(token)
}

/// `Set-Cookie` value. HttpOnly keeps the token away from JavaScript.
pub fn cookie(token: &str, secure: bool) -> HeaderValue {
    build_cookie(token, SESSION_SECS, secure)
}

pub fn clear_cookie(secure: bool) -> HeaderValue {
    build_cookie("", 0, secure)
}

fn build_cookie(value: &str, max_age: i64, secure: bool) -> HeaderValue {
    let secure = if secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{COOKIE_NAME}={value}; HttpOnly; SameSite=Lax; Path=/; Max-Age={max_age}{secure}"
    ))
    .expect("cookie is ASCII")
}

/// Deletes expired sessions now and then every hour.
pub fn spawn_cleanup(db: PgPool) {
    tokio::spawn(async move {
        let mut hourly = tokio::time::interval(Duration::from_secs(60 * 60));
        loop {
            hourly.tick().await;
            if let Err(e) = sqlx::query("DELETE FROM sessions WHERE expires_at <= now()")
                .execute(&db)
                .await
            {
                tracing::warn!("Expired session cleanup failed: {e}");
            }
        }
    });
}
