use axum::{Json, extract::State, http::StatusCode};
use sqlx::PgPool;
use ullm_core::error::AppResult;

use crate::models::{NewUser, User};

/// List all users
#[utoipa::path(
    get,
    path = "/api/v1/users",
    tag = "users",
    responses(
        (status = 200, description = "All users", body = Vec<User>),
        (status = 500, description = "Internal server error"),
    )
)]
pub async fn list_users(State(pool): State<PgPool>) -> AppResult<Json<Vec<User>>> {
    let users = sqlx::query_as::<_, User>("SELECT id, name, email FROM users ORDER BY id")
        .fetch_all(&pool)
        .await?;
    Ok(Json(users))
}

/// Create a user
#[utoipa::path(
    post,
    path = "/api/v1/users",
    tag = "users",
    request_body = NewUser,
    responses(
        (status = 201, description = "User created", body = User),
        (status = 409, description = "Email already exists", body = String, content_type = "text/plain"),
        (status = 500, description = "Internal server error"),
    )
)]
pub async fn create_user(
    State(pool): State<PgPool>,
    Json(new_user): Json<NewUser>,
) -> AppResult<(StatusCode, Json<User>)> {
    let user = sqlx::query_as::<_, User>(
        "INSERT INTO users (name, email) VALUES ($1, $2) RETURNING id, name, email",
    )
    .bind(&new_user.name)
    .bind(&new_user.email)
    .fetch_one(&pool)
    .await?;
    Ok((StatusCode::CREATED, Json(user)))
}
