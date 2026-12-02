mod db;
mod error;
mod models;
mod routes;
mod schema;

#[tokio::main]
async fn main() {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt::init();

    let database_url = std::env::var("DATABASE_URL").expect("DATABASE_URL must be set");
    let pool = db::init_pool(&database_url);
    let app = routes::router(pool);

    // 0.0.0.0, not [::]: Docker containers often have IPv6 disabled, so binding [::] fails there.
    let listener = tokio::net::TcpListener::bind("0.0.0.0:8000")
        .await
        .expect("Failed to bind port 8000");
    tracing::info!("🚀 Server running on port 8000");
    axum::serve(listener, app).await.expect("Server error");
}
