use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use diesel::prelude::*;
use diesel_async::RunQueryDsl; // must be diesel_async's RunQueryDsl, not diesel's
use serde::Serialize;
use utoipa::{OpenApi, ToSchema};
use utoipa_swagger_ui::SwaggerUi;

use crate::{
    db::DbPool,
    error::AppResult,
    models::{NewUser, User},
    schema::users,
};

#[derive(OpenApi)]
#[openapi(
    info(title = "Unified LLM API", version = "1.0.0"),
    paths(root, health, list_users, create_user),
    tags(
        (name = "system", description = "Service info and health"),
        (name = "users", description = "User management"),
    )
)]
struct ApiDoc;

pub fn router(pool: DbPool) -> Router {
    let v1 = Router::new()
        .route("/", get(root))
        .route("/health", get(health))
        .route("/users", get(list_users).post(create_user))
        .with_state(pool);

    Router::new()
        .route("/", get(root))
        .nest("/api/v1", v1)
        .merge(SwaggerUi::new("/swagger-ui").url("/api-docs/openapi.json", ApiDoc::openapi()))
}

/// Welcome message
#[utoipa::path(
    get,
    path = "/api/v1",
    tag = "system",
    responses((status = 200, description = "Welcome text", body = String, content_type = "text/plain"))
)]
async fn root() -> &'static str {
    "Welcome to the Unified LLM API"
}

#[derive(Serialize, ToSchema)]
struct Health {
    #[schema(example = "ok")]
    status: &'static str,
    #[schema(example = "up")]
    database: &'static str,
}

/// Health check: 200 when the database answers, 503 otherwise
#[utoipa::path(
    get,
    path = "/api/v1/health",
    tag = "system",
    responses(
        (status = 200, description = "App and database are healthy", body = Health),
        (status = 503, description = "Database is unreachable", body = Health),
    )
)]
async fn health(State(pool): State<DbPool>) -> (StatusCode, Json<Health>) {
    let db_ok = match pool.get().await {
        Ok(mut conn) => diesel::sql_query("SELECT 1")
            .execute(&mut conn)
            .await
            .is_ok(),
        Err(_) => false,
    };

    if db_ok {
        (
            StatusCode::OK,
            Json(Health {
                status: "ok",
                database: "up",
            }),
        )
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(Health {
                status: "error",
                database: "down",
            }),
        )
    }
}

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
async fn list_users(State(pool): State<DbPool>) -> AppResult<Json<Vec<User>>> {
    let mut conn = pool.get().await?;
    let all = users::table
        .select(User::as_select())
        .load(&mut conn)
        .await?;
    Ok(Json(all))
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
