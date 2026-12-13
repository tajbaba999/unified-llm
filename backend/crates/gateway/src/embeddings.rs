use axum::{body::Bytes, extract::State, response::Response};
use serde_json::Value;

use crate::{GatewayState, auth::KeyContext, error::LlmError, events, guardrails};

/// Embeddings (OpenAI-compatible)
///
/// OpenAI's `/embeddings` request format. Failures are retried, then the model's fallbacks
/// are tried. Not streamed. Anthropic-backed models return 400 (no embeddings API).
#[utoipa::path(
    post,
    path = "/v1/embeddings",
    tag = "openai",
    request_body(content = Object, description = "OpenAI embeddings request: `model`, `input`, optional `dimensions`, `encoding_format`, …"),
    security(("api_key" = [])),
    responses(
        (status = 200, description = "`list` of embedding objects with token `usage`"),
        (status = 400, description = "Invalid request, or the model's provider has no embeddings API"),
        (status = 401, description = "Missing, invalid or expired API key"),
        (status = 403, description = "Key blocked, or this key may not use the model"),
        (status = 404, description = "No such model, or it is disabled"),
        (status = 429, description = "Budget used up or rate limit reached"),
        (status = 502, description = "The provider returned an error"),
        (status = 503, description = "No provider could answer"),
    )
)]
pub async fn embeddings(
    State(state): State<GatewayState>,
    mut key: KeyContext,
    body: Bytes,
) -> Result<Response, LlmError> {
    // Parsed here, not with axum's `Json`, so a bad body gets an OpenAI-style error
    let mut req: Value = serde_json::from_slice(&body)
        .map_err(|e| LlmError::invalid_request(format!("The body isn't valid JSON: {e}")))?;
    if !req.is_object() {
        return Err(LlmError::invalid_request("The body must be a JSON object"));
    }
    (key.end_user, key.tags) = events::attribution(&mut req)?;
    guardrails::apply(&state, &mut req, &key).await?;
    state.llm.embeddings(req, &key).await
}
