use axum::Json;
use serde::Serialize;
use utoipa::ToSchema;

use crate::auth::KeyContext;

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
    responses(
        (status = 200, description = "Models this key may use", body = ModelList),
        (status = 401, description = "Missing, invalid or expired API key"),
        (status = 403, description = "Key blocked, or its owner may not call models"),
        (status = 429, description = "Budget used up or rate limit reached"),
    )
)]
pub async fn list_models(key: KeyContext) -> Json<ModelList> {
    // Replace with `state.llm.list_models().await` when the provider gateway lands
    let all: Vec<Model> = vec![];
    Json(ModelList {
        object: "list",
        data: all
            .into_iter()
            .filter(|m| key.allows_model(&m.id))
            .collect(),
    })
}
