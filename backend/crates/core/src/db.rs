use sqlx::PgPool;

/// Connects to Postgres and applies any pending migrations from `backend/migrations/`.
pub async fn init_pool(database_url: &str) -> PgPool {
    let pool = PgPool::connect(database_url)
        .await
        .expect("Failed to connect to Postgres");
    // Relative to this crate's directory
    sqlx::migrate!("../../migrations")
        .run(&pool)
        .await
        .expect("Failed to run migrations");
    pool
}
