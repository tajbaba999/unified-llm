use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use diesel::prelude::*;
use diesel_async::RunQueryDsl; // must be diesel_async's RunQueryDsl, not diesel's
use serde::Serialize;

use crate::{
    db::DbPool,
    error::AppResult,
    models::{NewUser, User},
    schema::users,
};

pub fn router(pool: DbPool) -> Router {
    let v1 = Router::new()
        .route("/", get(root))
        .route("/health", get(health))
        .route("/users", get(list_users).post(create_user))
        .with_state(pool);

    Router::new()
        .route("/", get(root))
        .nest("/api/v1", v1)
}

// GET /api/v1
async fn root() -> &'static str {
    "Welcome to the Unified LLM API"
}

#[derive(Serialize)]
struct Health {
    status: &'static str,
    database: &'static str,
}

// GET /api/v1/health -> 200 when the DB answers, 503 otherwise
async fn health(State(pool): State<DbPool>) -> (StatusCode, Json<Health>) {
    let db_ok = match pool.get().await {
        Ok(mut conn) => diesel::sql_query("SELECT 1").execute(&mut conn).await.is_ok(),
        Err(_) => false,
    };

    if db_ok {
        (StatusCode::OK, Json(Health { status: "ok", database: "up" }))
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(Health { status: "error", database: "down" }),
        )
    }
}

// GET /api/v1/users
async fn list_users(State(pool): State<DbPool>) -> AppResult<Json<Vec<User>>> {
    let mut conn = pool.get().await?;
    let all = users::table
        .select(User::as_select())
        .load(&mut conn)
        .await?;
    Ok(Json(all))
}

// POST /api/v1/users
async fn create_user(
    State(pool): State<DbPool>,
    Json(new_user): Json<NewUser>,
) -> AppResult<(StatusCode, Json<User>)> {
    let mut conn = pool.get().await?;
    let user = diesel::insert_into(users::table)
        .values(&new_user)
        .returning(User::as_returning())
        .get_result(&mut conn)
        .await?;
    Ok((StatusCode::CREATED, Json(user)))
}
