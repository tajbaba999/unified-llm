use axum::extract::FromRef;
use sqlx::PgPool;

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    /// Adds `Secure` to the session cookie. Off only for plain-http setups (`COOKIE_SECURE=false`).
    pub cookie_secure: bool,
    /// SHA-256 of `ULLM_MASTER_KEY`, if set
    pub master_key_hash: Option<String>,
    // TODO: add `pub login_limiter: Arc<auth::LoginLimiter>` once crates/api/src/auth exists
}

/// Lets handlers keep taking `State<PgPool>`.
impl FromRef<AppState> for PgPool {
    fn from_ref(state: &AppState) -> PgPool {
        state.db.clone()
    }
}
