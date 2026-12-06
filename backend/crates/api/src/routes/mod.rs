mod auth;
mod keys;
mod users;

use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    middleware,
    routing::{delete, get, patch, post},
};
use serde::Serialize;
use sqlx::PgPool;
use ullm_gateway::GatewayState;
use utoipa::{
    Modify, OpenApi, ToSchema,
    openapi::security::{ApiKey, ApiKeyValue, SecurityScheme},
};
use utoipa_swagger_ui::SwaggerUi;

use crate::{auth::session, state::AppState};

#[derive(OpenApi)]
#[openapi(
    info(title = "Unified LLM API", version = "1.0.0"),
    paths(
        root,
        health,
        auth::login,
        auth::logout,
        auth::me,
        auth::change_password,
        users::list_users,
        users::create_user,
        users::update_user,
        keys::list_keys,
        keys::create_key,
        keys::revoke_key,
    ),
    modifiers(&SecuritySchemes),
    tags(
        (name = "system", description = "Service info and health"),
        (name = "auth", description = "Sign in and sessions (cookie `ullm_session`)"),
        (name = "users", description = "User management"),
        (name = "keys", description = "API keys"),
    )
)]
struct ApiDoc;

struct SecuritySchemes;

impl Modify for SecuritySchemes {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "session",
            SecurityScheme::ApiKey(ApiKey::Cookie(ApiKeyValue::new(session::COOKIE_NAME))),
        );
    }
}

/// The admin API plus the LLM gateway (`/v1/*`), which brings its own state and auth.
pub fn router(state: AppState, gateway: GatewayState) -> Router {
    // Deny by default: everything here needs a session; handlers then check permissions.
    let signed_in = Router::new()
        .route("/auth/logout", post(auth::logout))
        .route("/auth/me", get(auth::me))
        .route("/auth/change-password", post(auth::change_password))
        .route("/users", get(users::list_users).post(users::create_user))
        .route("/users/{id}", patch(users::update_user))
        .route("/keys", get(keys::list_keys).post(keys::create_key))
        .route("/keys/{id}", delete(keys::revoke_key))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            session::require_session,
        ));

    let v1 = Router::new()
        .route("/", get(root))
        .route("/health", get(health))
        .route("/auth/login", post(auth::login))
        .merge(signed_in);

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
