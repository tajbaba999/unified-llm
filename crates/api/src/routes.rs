use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use diesel::prelude::*;
use diesel_async::RunQueryDsl; // must be diesel_async's RunQueryDsl, not diesel's

use crate::{
    db::DbPool,
    error::AppResult,
    models::{NewUser, User},
    schema::users,
};

pub fn router(pool: DbPool) -> Router {
    let api = Router::new()
        .route("/", get(root))
        .route("/users", get(list_users).post(create_user))
        .with_state(pool);

    Router::new()
        .route("/", get(root))
        .nest("/api", api)
}

// GET /api
async fn root() -> &'static str {
    "Welcome to the Unified LLM API"
}

// GET /api/users
async fn list_users(State(pool): State<DbPool>) -> AppResult<Json<Vec<User>>> {
    let mut conn = pool.get().await?;
    let all = users::table
        .select(User::as_select())
        .load(&mut conn)
        .await?;
    Ok(Json(all))
}

// POST /api/users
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
