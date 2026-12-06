use axum::extract::FromRef;
use sqlx::PgPool;

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    /// Adds `Secure` to the session cookie. Off only for plain-http setups (`COOKIE_SECURE=false`).
    pub cookie_secure: bool,
}

/// Lets handlers keep taking `State<PgPool>`.
impl FromRef<AppState> for PgPool {
    fn from_ref(state: &AppState) -> PgPool {
        state.db.clone()
    }
}
