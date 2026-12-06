//! The OpenAI-compatible LLM gateway (`/v1/*`).
//! A server mounts it with [`router`] and adds [`ApiDoc`] to its OpenAPI document.

mod auth;
mod error;
mod limits;
mod models;
mod spend;

use std::sync::Arc;

use axum::{Router, routing::get};
use sqlx::PgPool;
use utoipa::{
    Modify, OpenApi,
    openapi::security::{Http, HttpAuthScheme, SecurityScheme},
};

#[derive(Clone)]
pub struct GatewayState {
    pub db: PgPool,
    /// SHA-256 of `ULLM_MASTER_KEY`, if set
    pub master_key_hash: Option<String>,
    pub(crate) limiter: Arc<limits::RateLimiter>,
}

impl GatewayState {
    pub fn new(db: PgPool, master_key_hash: Option<String>) -> Self {
        Self {
            db,
            master_key_hash,
            limiter: Arc::default(),
        }
    }
}

/// The gateway's routes with their state applied, ready to merge into any server.
pub fn router(state: GatewayState) -> Router {
    Router::new()
        .route("/v1/models", get(models::list_models))
        .with_state(state)
}

#[derive(OpenApi)]
#[openapi(
    paths(models::list_models),
    modifiers(&ApiKeyScheme),
    tags((name = "openai", description = "OpenAI-compatible API, authenticated with an API key")),
)]
pub struct ApiDoc;

struct ApiKeyScheme;

impl Modify for ApiKeyScheme {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        openapi
            .components
            .get_or_insert_with(Default::default)
            .add_security_scheme(
                "api_key",
                SecurityScheme::Http(Http::new(HttpAuthScheme::Bearer)),
            );
    }
}
