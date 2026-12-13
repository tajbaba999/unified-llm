mod audit;
mod auth;
mod budget;
mod models;
mod routes;
mod state;

use std::sync::Arc;

use auth::LoginLimiter;
use state::AppState;
use ullm_core::{crypto::SecretBox, db, tokens};
use ullm_gateway::GatewayState;

#[tokio::main]
async fn main() {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt::init();

    let master_key_hash = tokens::master_key_hash_from_env();
    let secrets = Arc::new(SecretBox::from_env());
    let database_url = std::env::var("DATABASE_URL").expect("DATABASE_URL must be set");
    let pool = db::init_pool(&database_url).await;
    auth::bootstrap_admin(&pool).await;
    auth::session::spawn_cleanup(pool.clone());
    budget::spawn_resets(pool.clone());
    ullm_gateway::spawn_request_log_cleanup(pool.clone());

    // shares rate limits and login lockouts across instances
    let redis = ullm_gateway::redis_from_env().await;

    let gateway = GatewayState::new(
        pool.clone(),
        master_key_hash.clone(),
        secrets.clone(),
        redis.clone(),
    );
    let state = AppState {
        db: pool,
        // Browsers ignore Secure cookies over plain http, so http-only setups turn it off
        cookie_secure: std::env::var("COOKIE_SECURE").as_deref() != Ok("false"),
        master_key_hash,
        login_limiter: Arc::new(LoginLimiter::new(redis)),
        secrets,
        sso: auth::sso::Sso::from_env().map(Arc::new),
    };
    if state.sso.is_some() {
        tracing::info!("Single sign-on is on");
    }
    let app = routes::router(state, gateway);

    // 0.0.0.0, not [::]: Docker containers often have IPv6 disabled, so binding [::] fails there.
    let port = std::env::var("PORT").unwrap_or_else(|_| "8000".into());
    let listener = tokio::net::TcpListener::bind(format!("0.0.0.0:{port}"))
        .await
        .unwrap_or_else(|e| panic!("Failed to bind port {port}: {e}"));
    tracing::info!("🚀 Server running on port {port}");
    axum::serve(listener, app).await.expect("Server error");
}
