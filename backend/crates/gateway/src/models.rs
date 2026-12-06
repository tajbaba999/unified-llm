use axum::Json;
use serde::Serialize;
use utoipa::ToSchema;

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
/// Empty until model providers are configured.
#[utoipa::path(
    get,
    path = "/v1/models",
    tag = "openai",
    responses((status = 200, description = "Available models", body = ModelList))
)]
pub async fn list_models() -> Json<ModelList> {
    Json(ModelList {
        object: "list",
        data: vec![],
    })
}
