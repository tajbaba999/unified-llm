use axum::{body::Bytes, extract::State, http::HeaderValue, response::Response};
use serde_json::Value;

use crate::{GatewayState, auth::KeyContext, error::LlmError, events, guardrails};

/// Chat completion (OpenAI-compatible)
///
/// OpenAI's request format for every provider. Failures are retried, then the model's
/// fallbacks are tried; `model` in the reply says which model answered.
#[utoipa::path(
    post,
    path = "/v1/chat/completions",
    tag = "openai",
    request_body(content = Object, description = "OpenAI chat completion request: `model`, `messages`, optional `stream`, `tools`, …"),
    security(("api_key" = [])),
    responses(
        (status = 200, description = "`chat.completion` JSON, or `text/event-stream` of `chat.completion.chunk`s"),
        (status = 400, description = "Invalid request"),
        (status = 401, description = "Missing, invalid or expired API key"),
        (status = 403, description = "Key blocked, or this key may not use the model"),
        (status = 404, description = "No such model, or it is disabled"),
        (status = 429, description = "Budget used up or rate limit reached"),
        (status = 502, description = "The provider returned an error"),
        (status = 503, description = "No provider could answer"),
    )
)]
pub async fn chat_completions(
    State(state): State<GatewayState>,
    key: KeyContext,
    body: Bytes,
) -> Result<Response, LlmError> {
    chat(&state, key, body).await
}

pub(crate) async fn chat(
    state: &GatewayState,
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
    let ran = guardrails::apply(state, &mut req, &key).await?;
    let mut resp = state.llm.chat(req, &key).await?;
    if let Ok(v) = HeaderValue::from_str(&ran.join(", "))
        && !ran.is_empty()
    {
        resp.headers_mut().insert("x-ullm-guardrails", v);
    }
    Ok(resp)
}
