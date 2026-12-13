//! Provider APIs passed through as they are (Anthropic's Messages, OpenAI's Responses, images,
//! audio, rerank, moderations): the gateway only resolves `model`, checks the key, retries
//! and falls back, and records usage.

use axum::{
    body::Bytes,
    extract::{FromRequest, Multipart, Request, State},
    http::header,
    response::Response,
};
use serde_json::Value;

use crate::{
    GatewayState,
    auth::KeyContext,
    error::LlmError,
    events, guardrails,
    providers::{self, Api, Part, Payload},
};

macro_rules! endpoint {
    ($name:ident, $api:ident, $path:tt, $tag:tt, $content_type:tt, $summary:tt, $req:tt, $ok:tt) => {
        #[doc = $summary]
        #[utoipa::path(
            post,
            path = $path,
            tag = $tag,
            request_body(content = Object, content_type = $content_type, description = $req),
            security(("api_key" = [])),
            responses(
                (status = 200, description = $ok),
                (status = 400, description = "Invalid request, or the model's provider doesn't have this API"),
                (status = 401, description = "Missing, invalid or expired API key"),
                (status = 403, description = "Key blocked, or this key may not use the model"),
                (status = 404, description = "No such model, or it is disabled"),
                (status = 429, description = "Budget used up or rate limit reached"),
                (status = 502, description = "The provider returned an error"),
                (status = 503, description = "No provider could answer"),
            )
        )]
        pub async fn $name(
            State(state): State<GatewayState>,
            key: KeyContext,
            req: Request,
        ) -> Result<Response, LlmError> {
            pass(state, key, req, &providers::$api).await
        }
    };
}

endpoint!(
    messages,
    MESSAGES,
    "/v1/messages",
    "anthropic",
    "application/json",
    "Messages (Anthropic-compatible), for Claude Code and the Anthropic SDKs",
    "Anthropic Messages request: `model`, `max_tokens`, `messages`, optional `stream`, `tools`, `thinking`, …",
    "`message` JSON, or `text/event-stream` of Anthropic's events"
);
endpoint!(
    count_tokens,
    COUNT_TOKENS,
    "/v1/messages/count_tokens",
    "anthropic",
    "application/json",
    "Count tokens (Anthropic-compatible)",
    "The same body as `/v1/messages`",
    "`{ \"input_tokens\": n }`"
);
endpoint!(
    responses,
    RESPONSES,
    "/v1/responses",
    "openai",
    "application/json",
    "Responses (OpenAI-compatible)",
    "OpenAI Responses request: `model`, `input`, optional `instructions`, `tools`, `stream`, …",
    "`response` JSON, or `text/event-stream` of response events"
);
endpoint!(
    image_generations,
    IMAGE_GENERATIONS,
    "/v1/images/generations",
    "openai",
    "application/json",
    "Image generation (OpenAI-compatible)",
    "`model`, `prompt`, optional `n`, `size`, `quality`, …",
    "The images, as `b64_json` or `url`"
);
endpoint!(
    image_edits,
    IMAGE_EDITS,
    "/v1/images/edits",
    "openai",
    "multipart/form-data",
    "Image edits (OpenAI-compatible)",
    "Multipart form: `model`, `image` file(s), `prompt`, optional `mask`, …",
    "The images, as `b64_json` or `url`"
);
endpoint!(
    speech,
    SPEECH,
    "/v1/audio/speech",
    "openai",
    "application/json",
    "Text to speech (OpenAI-compatible)",
    "`model`, `input`, `voice`, optional `response_format`, `speed`, …",
    "The audio file (mp3 unless `response_format` says otherwise)"
);
endpoint!(
    transcriptions,
    TRANSCRIPTIONS,
    "/v1/audio/transcriptions",
    "openai",
    "multipart/form-data",
    "Speech to text (OpenAI-compatible)",
    "Multipart form: `model`, `file` (audio), optional `language`, `prompt`, `response_format`, …",
    "The transcript: JSON, or text/srt/vtt per `response_format`"
);
endpoint!(
    translations,
    TRANSLATIONS,
    "/v1/audio/translations",
    "openai",
    "multipart/form-data",
    "Speech to English text (OpenAI-compatible)",
    "Multipart form: `model`, `file` (audio), optional `prompt`, `response_format`",
    "The English transcript"
);
endpoint!(
    rerank,
    RERANK,
    "/v1/rerank",
    "openai",
    "application/json",
    "Rerank (Cohere/Jina-compatible)",
    "`model`, `query`, `documents`, optional `top_n`",
    "The documents' indexes and relevance scores, best first"
);
endpoint!(
    moderations,
    MODERATIONS,
    "/v1/moderations",
    "openai",
    "application/json",
    "Moderation (OpenAI-compatible)",
    "`model`, `input` (text, or text and images)",
    "Flagged categories and scores per input"
);

/// JSON or a multipart upload, by the body's `Content-Type`
async fn pass(
    state: GatewayState,
    mut key: KeyContext,
    req: Request,
    api: &Api,
) -> Result<Response, LlmError> {
    let headers = req.headers().clone();
    let is_form = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.starts_with("multipart/form-data"));
    let payload = if is_form {
        let mut form = Multipart::from_request(req, &())
            .await
            .map_err(|e| LlmError::invalid_request(e.body_text()))?;
        let mut parts = vec![];
        while let Some(field) = form
            .next_field()
            .await
            .map_err(|e| LlmError::invalid_request(e.body_text()))?
        {
            let name = field.name().unwrap_or_default().to_string();
            let file_name = field.file_name().map(str::to_string);
            let content_type = field.content_type().map(str::to_string);
            let data = field
                .bytes()
                .await
                .map_err(|e| LlmError::invalid_request(e.body_text()))?;
            parts.push(Part {
                name,
                file_name,
                content_type,
                data,
            });
        }
        Payload::Form(parts)
    } else {
        let body = Bytes::from_request(req, &())
            .await
            .map_err(|e| LlmError::invalid_request(e.body_text()))?;
        // Parsed here, not with axum's `Json`, so a bad body gets an OpenAI-style error
        let mut req: Value = serde_json::from_slice(&body)
            .map_err(|e| LlmError::invalid_request(format!("The body isn't valid JSON: {e}")))?;
        if !req.is_object() {
            return Err(LlmError::invalid_request("The body must be a JSON object"));
        }
        (key.end_user, key.tags) = events::attribution(&mut req)?;
        guardrails::apply(&state, &mut req, &key).await?;
        Payload::Json(req)
    };
    state.llm.proxy(api, payload, &headers, &key).await
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, time::Duration};

    use reqwest::multipart::{Form, Part};
    use serde_json::{Value, json};
    use ullm_core::{crypto::SecretBox, tokens::sha256_hex};

    use crate::{GatewayState, router};

    /// The real routes, up to the model lookup (which needs the database)
    #[tokio::test]
    async fn routes_read_json_and_uploads() {
        let db = sqlx::postgres::PgPoolOptions::new()
            .acquire_timeout(Duration::from_millis(100))
            .connect_lazy("postgres://localhost:1/none")
            .unwrap();
        let secrets = Arc::new(SecretBox::from_hex(&"00".repeat(32)).unwrap());
        let state = GatewayState::new(db, Some(sha256_hex("sk-master")), secrets, None);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });
        let http = reqwest::Client::new();
        let error = |r: reqwest::Response| async move {
            let status = r.status().as_u16();
            let body: Value = r.json().await.unwrap();
            (
                status,
                body["error"]["message"].as_str().unwrap().to_string(),
            )
        };

        // An upload is read (to find there's no `model`); Anthropic's key header works too
        let form = Form::new().part("file", Part::bytes(b"RIFF".to_vec()).file_name("a.wav"));
        let r = http
            .post(format!("{url}/v1/audio/transcriptions"))
            .header("x-api-key", "sk-master")
            .multipart(form)
            .send()
            .await
            .unwrap();
        assert_eq!(error(r).await, (400, "`model` is required".into()));

        let r = http
            .post(format!("{url}/v1/messages"))
            .bearer_auth("sk-master")
            .body("[1]")
            .send()
            .await
            .unwrap();
        assert_eq!(
            error(r).await,
            (400, "The body must be a JSON object".into())
        );

        let r = http
            .post(format!("{url}/v1/rerank"))
            .json(&json!({ "model": "m" }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 401);
    }
}
