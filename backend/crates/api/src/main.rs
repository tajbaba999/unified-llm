mod models;
mod routes;

use ullm_core::db;
use ullm_gateway::GatewayState;

#[tokio::main]
async fn main() {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt::init();

    let database_url = std::env::var("DATABASE_URL").expect("DATABASE_URL must be set");
    let pool = db::init_pool(&database_url).await;

    let gateway = GatewayState { db: pool.clone() };
    let app = routes::router(pool, gateway);

    // 0.0.0.0, not [::]: Docker containers often have IPv6 disabled, so binding [::] fails there.
    let port = std::env::var("PORT").unwrap_or_else(|_| "8000".into());
    let listener = tokio::net::TcpListener::bind(format!("0.0.0.0:{port}"))
        .await
        .unwrap_or_else(|e| panic!("Failed to bind port {port}: {e}"));
    tracing::info!("🚀 Server running on port {port}");
    axum::serve(listener, app).await.expect("Server error");
}
