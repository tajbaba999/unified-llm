//! The OpenAI-compatible LLM gateway (`/v1/*`).
//! A server mounts it with [`router`] and adds [`ApiDoc`] to its OpenAPI document.

mod alerts;
mod auth;
mod cache;
mod chat;
mod embeddings;
mod error;
mod events;
mod gateway;
mod limits;
pub use events::spawn_cleanup as spawn_request_log_cleanup;
pub use limits::redis_from_env;
mod metrics;
mod models;
mod providers;
mod registry;
mod spend;
mod sse;

use std::sync::Arc;

use axum::{
    Router,
    extract::{DefaultBodyLimit, State},
    http::header,
    response::IntoResponse,
    routing::{get, post},
};
use sqlx::PgPool;
use ullm_core::crypto::SecretBox;

use crate::metrics::Metrics;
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
    pub(crate) metrics: Arc<Metrics>,
    pub(crate) llm: Arc<gateway::Gateway>,
}

impl GatewayState {
    /// `redis`: shares rate-limit counts across instances and holds the response cache
    /// (see `redis_from_env`); `None` = limits in memory, no cache
    pub fn new(
        db: PgPool,
        master_key_hash: Option<String>,
        secrets: Arc<SecretBox>,
        redis: Option<redis::aio::ConnectionManager>,
    ) -> Self {
        let limiter = Arc::new(limits::RateLimiter::new(redis.clone()));
        let metrics = Arc::new(Metrics::new());
        Self {
            llm: Arc::new(gateway::Gateway::new(
                db.clone(),
                secrets,
                limiter.clone(),
                metrics.clone(),
                redis,
            )),
            db,
            master_key_hash,
            limiter,
            metrics,
        }
    }
}

/// The gateway's routes with their state applied, ready to merge into any server.
pub fn router(state: GatewayState) -> Router {
    Router::new()
        .route("/v1/models", get(models::list_models))
        .route("/v1/chat/completions", post(chat::chat_completions))
        .route("/v1/embeddings", post(embeddings::embeddings))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        // Prometheus scrape endpoint (unauthenticated, low-sensitivity aggregates — firewall it
        // off from the public internet if that matters to you).
        .route("/metrics", get(prometheus_metrics))
        .with_state(state)
}

/// `GET /metrics` in Prometheus text format.
async fn prometheus_metrics(State(state): State<GatewayState>) -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, metrics::CONTENT_TYPE)],
        state.metrics.render(),
    )
}

#[derive(OpenApi)]
#[openapi(
    paths(models::list_models, chat::chat_completions, embeddings::embeddings),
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
