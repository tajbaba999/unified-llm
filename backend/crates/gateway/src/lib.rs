//! The OpenAI-compatible LLM gateway (`/v1/*`).
//! A server mounts it with [`router`] and adds [`ApiDoc`] to its OpenAPI document.

mod auth;
mod chat;
mod error;
mod gateway;
mod limits;
mod models;
mod providers;
mod registry;
mod spend;
mod sse;

use std::sync::Arc;

use axum::{
    Router,
    extract::DefaultBodyLimit,
    routing::{get, post},
};
use sqlx::PgPool;
use ullm_core::crypto::SecretBox;
use utoipa::{
    Modify, OpenApi,
    openapi::security::{Http, HttpAuthScheme, SecurityScheme},
};

/// Chat requests can carry base64 images, well past axum's 2 MB default
const MAX_BODY_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone)]
pub struct GatewayState {
    pub db: PgPool,
    /// SHA-256 of `ULLM_MASTER_KEY`, if set
    pub master_key_hash: Option<String>,
    pub(crate) limiter: Arc<limits::RateLimiter>,
    pub(crate) llm: Arc<gateway::Gateway>,
}

impl GatewayState {
    pub fn new(db: PgPool, master_key_hash: Option<String>, secrets: Arc<SecretBox>) -> Self {
        Self {
            llm: Arc::new(gateway::Gateway::new(db.clone(), secrets)),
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
        .route("/v1/chat/completions", post(chat::chat_completions))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .with_state(state)
}

#[derive(OpenApi)]
#[openapi(
    paths(models::list_models, chat::chat_completions),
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
