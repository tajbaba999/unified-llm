use axum::Json;
use serde::Serialize;
use ullm_core::{error::AppResult, permissions::Permission};
use utoipa::ToSchema;

use crate::api_key::ApiKeyAuth;

/// OpenAI-compatible model list
#[derive(Serialize, ToSchema)]
pub struct ModelList {
    #[schema(example = "list")]
    pub object: &'static str,
    pub data: Vec<Model>,
}

/// One model (none yet: the list fills in once model providers are configured)
#[derive(Serialize, ToSchema)]
pub struct Model {
    pub id: String,
    pub object: &'static str,
    pub created: i64,
    pub owned_by: String,
}

/// List models (OpenAI-compatible)
///
/// Authenticate with `Authorization: Bearer <API key>` or the master key.
/// Empty until model providers are configured.
#[utoipa::path(
    get,
    path = "/v1/models",
    tag = "openai",
    security(("api_key" = [])),
    responses(
        (status = 200, description = "Available models", body = ModelList),
        (status = 401, description = "Missing, invalid, revoked or expired API key", body = String, content_type = "text/plain"),
        (status = 403, description = "The key's owner lacks `models:read`", body = String, content_type = "text/plain"),
    )
)]
pub async fn list_models(key: ApiKeyAuth) -> AppResult<Json<ModelList>> {
    key.require(Permission::ModelsRead)?;
    Ok(Json(ModelList {
        object: "list",
        data: vec![],
    }))
}
