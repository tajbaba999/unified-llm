mod users;

use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use serde::Serialize;
use sqlx::PgPool;
use ullm_gateway::GatewayState;
use utoipa::{OpenApi, ToSchema};
use utoipa_swagger_ui::SwaggerUi;

use crate::state::AppState;

#[derive(OpenApi)]
#[openapi(
    info(title = "Unified LLM API", version = "1.0.0"),
    paths(root, health, users::list_users, users::create_user),
    tags(
        (name = "system", description = "Service info and health"),
        (name = "users", description = "User management"),
    )
)]
struct ApiDoc;

/// The admin API plus the LLM gateway (`/v1/*`), which brings its own state.
pub fn router(state: AppState, gateway: GatewayState) -> Router {
    let v1 = Router::new()
        .route("/", get(root))
        .route("/health", get(health))
        .route("/users", get(users::list_users).post(users::create_user));

    Router::new()
        .route("/", get(root))
        .nest("/api/v1", v1)
        .with_state(state)
        .merge(ullm_gateway::router(gateway))
        .merge(SwaggerUi::new("/swagger-ui").url(
            "/api-docs/openapi.json",
            ApiDoc::openapi().merge_from(ullm_gateway::ApiDoc::openapi()),
        ))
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
async fn health(State(pool): State<PgPool>) -> (StatusCode, Json<Health>) {
    let db_ok = sqlx::query("SELECT 1").execute(&pool).await.is_ok();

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
