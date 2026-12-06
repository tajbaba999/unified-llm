use axum::Json;

use crate::{
    auth::{api_key::ApiKeyAuth, permissions::Permission},
    error::AppResult,
    models::ModelList,
};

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
