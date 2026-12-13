use std::sync::Arc;

use axum::extract::FromRef;
use sqlx::PgPool;
use ullm_core::crypto::SecretBox;

use crate::auth::{LoginLimiter, sso::Sso};

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    /// Adds `Secure` to the session cookie. Off only for plain-http setups (`COOKIE_SECURE=false`).
    pub cookie_secure: bool,
    /// SHA-256 of `ULLM_MASTER_KEY`, if set
    pub master_key_hash: Option<String>,
    pub login_limiter: Arc<LoginLimiter>,
    pub secrets: Arc<SecretBox>,
    /// Single sign-on, when `SSO_ISSUER` is set
    pub sso: Option<Arc<Sso>>,
}

/// Lets handlers keep taking `State<PgPool>`.
impl FromRef<AppState> for PgPool {
    fn from_ref(state: &AppState) -> PgPool {
        state.db.clone()
    }
}
