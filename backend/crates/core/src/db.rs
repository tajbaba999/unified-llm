use std::time::Duration;

use sqlx::{PgPool, postgres::PgPoolOptions};

/// Connects to Postgres (bundled or external, e.g. Neon) and applies any pending
/// migrations from `backend/migrations/`.
pub async fn init_pool(database_url: &str) -> PgPool {
    let pool = PgPoolOptions::new()
        // Managed databases limit connections; one server needs only a few
        .max_connections(10)
        // Serverless databases (Neon) that scaled to zero take a moment to wake up
        .acquire_timeout(Duration::from_secs(30))
        .connect(database_url)
        .await
        .expect("Failed to connect to Postgres (check DATABASE_URL)");
    // Relative to this crate's directory
    sqlx::migrate!("../../migrations")
        .run(&pool)
        .await
        .expect("Failed to run migrations");
    pool
}
