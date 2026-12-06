//! The OpenAI-compatible LLM gateway (`/v1/*`).
//! A server mounts it with [`router`] and adds [`ApiDoc`] to its OpenAPI document.

mod models;

use axum::{Router, routing::get};
use sqlx::PgPool;
use utoipa::OpenApi;

#[derive(Clone)]
pub struct GatewayState {
    pub db: PgPool,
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
    tags((name = "openai", description = "OpenAI-compatible API")),
)]
pub struct ApiDoc;
