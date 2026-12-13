use axum::{Json, extract::State};
use chrono::{DateTime, Utc};
use serde::Serialize;
use utoipa::ToSchema;

use crate::{GatewayState, auth::KeyContext, error::LlmError};

/// OpenAI-compatible model list
#[derive(Serialize, ToSchema)]
pub struct ModelList {
    #[schema(example = "list")]
    pub object: &'static str,
    pub data: Vec<Model>,
}

#[derive(Serialize, ToSchema)]
pub struct Model {
    #[schema(example = "openai/gpt-4o-mini")]
    pub id: String,
    #[schema(example = "model")]
    pub object: &'static str,
    pub created: i64,
    /// The provider's name
    pub owned_by: String,
}

/// List models (OpenAI-compatible)
///
/// The enabled models that this key may use.
#[utoipa::path(
    get,
    path = "/v1/models",
    tag = "openai",
    security(("api_key" = [])),
    responses(
        (status = 200, description = "Models this key may use", body = ModelList),
        (status = 401, description = "Missing, invalid or expired API key"),
        (status = 403, description = "Key blocked, or its owner may not call models"),
        (status = 429, description = "Budget used up or rate limit reached"),
    )
)]
pub async fn list_models(
    State(state): State<GatewayState>,
    key: KeyContext,
) -> Result<Json<ModelList>, LlmError> {
    list(&state, &key).await.map(Json)
}

pub(crate) async fn list(state: &GatewayState, key: &KeyContext) -> Result<ModelList, LlmError> {
    let rows: Vec<(String, String, DateTime<Utc>)> = sqlx::query_as(
        // Models with a deployment that can serve them; owned_by is one of its providers
        "SELECT m.name, min(p.name), m.created_at FROM models m
         JOIN model_deployments d ON d.model_id = m.id AND d.enabled
         JOIN providers p ON p.id = d.provider_id AND p.enabled
         WHERE m.enabled GROUP BY m.id ORDER BY m.name",
    )
    .fetch_all(&state.db)
    .await
    .map_err(LlmError::internal)?;
    Ok(ModelList {
        object: "list",
        data: rows
            .into_iter()
            .filter(|(id, ..)| key.allows_model(id))
            .map(|(id, owned_by, created)| Model {
                id,
                object: "model",
                created: created.timestamp(),
                owned_by,
            })
            .collect(),
    })
}
