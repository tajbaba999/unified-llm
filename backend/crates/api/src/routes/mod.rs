mod audit_log;
mod auth;
pub mod guardrails;
mod keys;
mod llm_models;
mod playground;
mod providers;
mod teams;
mod usage;
mod users;

use axum::{
    Extension, Json, Router,
    extract::State,
    http::StatusCode,
    routing::{delete, get, patch, post},
};
use serde::Serialize;
use sqlx::PgPool;
use ullm_gateway::GatewayState;
use utoipa::{
    Modify, OpenApi, ToSchema,
    openapi::security::{ApiKey, ApiKeyValue, Http, HttpAuthScheme, SecurityScheme},
};
use utoipa_swagger_ui::SwaggerUi;

use crate::{auth::session, state::AppState};

#[derive(OpenApi)]
#[openapi(
    info(title = "Unified LLM API", version = "1.0.0"),
    paths(root, health,
        auth::login, auth::logout, auth::me, auth::change_password,
        auth::sso_status, auth::sso_login, auth::sso_callback,
        users::list_users, users::create_user, users::update_user,
        teams::list_teams, teams::create_team, teams::update_team,
        teams::list_members, teams::add_member, teams::remove_member,
        keys::list_keys, keys::create_key, keys::update_key, keys::delete_key,
        keys::block_key, keys::unblock_key, keys::regenerate_key,
        providers::list_providers, providers::create_provider, providers::update_provider,
        providers::delete_provider, providers::test_provider,
        guardrails::list_guardrails, guardrails::create_guardrail, guardrails::update_guardrail,
        guardrails::delete_guardrail,
        playground::models, playground::chat,
        llm_models::list_models, llm_models::create_model, llm_models::update_model,
        llm_models::delete_model,
        llm_models::list_deployments, llm_models::create_deployment,
        llm_models::update_deployment, llm_models::delete_deployment,
        usage::analytics,
        usage::logs, usage::log_detail,
        audit_log::list,
    ),
    modifiers(&SecuritySchemes),
    tags(
        (name = "system", description = "Service info and health"),
        (name = "auth", description = "Sign in (cookie `ullm_session`) or send `Authorization: Bearer <master key>`"),
        (name = "users", description = "Users and global roles"),
        (name = "teams", description = "Teams, members and team admins"),
        (name = "keys", description = "Virtual API keys"),
        (name = "providers", description = "Where requests go: OpenAI, Anthropic and compatible servers, with encrypted API keys"),
        (name = "playground", description = "Chat with the catalog from the dashboard, as yourself or with a virtual key"),
        (name = "guardrails", description = "Checks on requests before they reach a provider: personal data, blocked words, moderation"),
        (name = "models", description = "The model catalog: names callers use, their provider, fallbacks and prices"),
        (name = "usage", description = "Request and spend analytics from the request log"),
        (name = "audit", description = "Who changed what through the admin API"),
    )
)]
struct ApiDoc;

#[cfg(test)]
mod openapi_dump {
    use utoipa::OpenApi;

    /// Writes the merged OpenAPI doc to `$OPENAPI_OUT` for frontend schema codegen, with no
    /// running server or database. A no-op unless the env var is set.
    #[test]
    fn dump() {
        let Ok(path) = std::env::var("OPENAPI_OUT") else {
            return;
        };
        let doc = super::ApiDoc::openapi().merge_from(ullm_gateway::ApiDoc::openapi());
        std::fs::write(&path, serde_json::to_string_pretty(&doc).unwrap()).unwrap();
    }

    /// Swagger mounts at /api/v1/swagger-ui, which overlaps the /api/v1 nest. axum panics on a
    /// route conflict when the table is built, so this fails here instead of at server startup.
    #[test]
    fn swagger_mounts_under_api_v1() {
        use axum::{Router, routing::get};
        use utoipa_swagger_ui::SwaggerUi;
        let v1 = Router::<()>::new().route("/health", get(|| async {}));
        let app: Router<()> =
            Router::new()
                .nest("/api/v1", v1)
                .merge(SwaggerUi::new("/api/v1/swagger-ui").url(
                    "/api/v1/api-docs/openapi.json",
                    super::ApiDoc::openapi().merge_from(ullm_gateway::ApiDoc::openapi()),
                ));
        let _ = app.into_make_service();
    }
}

struct SecuritySchemes;

impl Modify for SecuritySchemes {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let c = openapi.components.get_or_insert_with(Default::default);
        c.add_security_scheme(
            "session",
            SecurityScheme::ApiKey(ApiKey::Cookie(ApiKeyValue::new(session::COOKIE_NAME))),
        );
        c.add_security_scheme(
            "bearer",
            SecurityScheme::Http(Http::new(HttpAuthScheme::Bearer)),
        );
    }
}

/// The admin API plus the LLM gateway (`/v1/*`), which brings its own state.
pub fn router(state: AppState, gateway: GatewayState) -> Router {
    let v1 = Router::new()
        .route("/", get(root))
        .route("/health", get(health))
        .route("/auth/login", post(auth::login))
        .route("/auth/logout", post(auth::logout))
        .route("/auth/sso", get(auth::sso_status))
        .route("/auth/sso/login", get(auth::sso_login))
        .route("/auth/sso/callback", get(auth::sso_callback))
        .route("/auth/me", get(auth::me))
        .route("/auth/change-password", post(auth::change_password))
        .route("/users", get(users::list_users).post(users::create_user))
        .route("/users/{id}", patch(users::update_user))
        .route("/teams", get(teams::list_teams).post(teams::create_team))
        .route("/teams/{id}", patch(teams::update_team))
        .route(
            "/teams/{id}/members",
            get(teams::list_members).post(teams::add_member),
        )
        .route(
            "/teams/{id}/members/{user_id}",
            delete(teams::remove_member),
        )
        .route("/keys", get(keys::list_keys).post(keys::create_key))
        .route(
            "/keys/{id}",
            patch(keys::update_key).delete(keys::delete_key),
        )
        .route("/keys/{id}/block", post(keys::block_key))
        .route("/keys/{id}/unblock", post(keys::unblock_key))
        .route("/keys/{id}/regenerate", post(keys::regenerate_key))
        .route(
            "/guardrails",
            get(guardrails::list_guardrails).post(guardrails::create_guardrail),
        )
        .route(
            "/guardrails/{id}",
            patch(guardrails::update_guardrail).delete(guardrails::delete_guardrail),
        )
        .route(
            "/providers",
            get(providers::list_providers).post(providers::create_provider),
        )
        .route(
            "/providers/{id}",
            patch(providers::update_provider).delete(providers::delete_provider),
        )
        .route(
            "/providers/{id}/test",
            post(providers::test_provider).layer(Extension(gateway.clone())),
        )
        .route(
            "/models",
            get(llm_models::list_models).post(llm_models::create_model),
        )
        .route(
            "/models/{id}",
            patch(llm_models::update_model).delete(llm_models::delete_model),
        )
        .route(
            "/models/{id}/deployments",
            get(llm_models::list_deployments).post(llm_models::create_deployment),
        )
        .route(
            "/models/{id}/deployments/{dep_id}",
            patch(llm_models::update_deployment).delete(llm_models::delete_deployment),
        )
        .route(
            "/playground/models",
            get(playground::models).layer(Extension(gateway.clone())),
        )
        .route(
            "/playground/chat/completions",
            post(playground::chat).layer(Extension(gateway.clone())),
        )
        .route("/usage/analytics", get(usage::analytics))
        .route("/usage/logs", get(usage::logs))
        .route("/usage/logs/{id}", get(usage::log_detail))
        .route("/audit", get(audit_log::list));

    Router::new()
        .route("/", get(root))
        .nest("/api/v1", v1)
        .with_state(state)
        .merge(ullm_gateway::router(gateway))
        .merge(SwaggerUi::new("/api/v1/swagger-ui").url(
            "/api/v1/api-docs/openapi.json",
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
