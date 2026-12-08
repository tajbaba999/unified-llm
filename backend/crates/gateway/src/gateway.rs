//! Sends a chat request to the model's provider, with retries and the model's fallbacks.

use std::{collections::VecDeque, sync::Arc, time::Duration};

use axum::{
    Json,
    body::Body,
    http::header,
    response::{IntoResponse, Response},
};
use bytes::Bytes;
use futures_util::{StreamExt, stream};
use reqwest::Client;
use serde_json::{Value, json};
use sqlx::PgPool;
use ullm_core::{crypto::SecretBox, llm::ProviderKind};

use crate::{
    error::LlmError,
    providers::{self, Failure, Upstream, anthropic},
    registry::{self, Deployment},
    sse,
};

/// Longest wait between retries, whatever `Retry-After` asks for
const MAX_BACKOFF: Duration = Duration::from_secs(10);

pub struct Gateway {
    http: Client,
    db: PgPool,
    secrets: Arc<SecretBox>,
    max_retries: u32,
    timeout: Duration,
}

impl Gateway {
    /// Providers and models come from the database. Only the timeout and retry count are
    /// server settings (optional env, no secrets).
    pub fn new(db: PgPool, secrets: Arc<SecretBox>) -> Self {
        let env_u64 = |k: &str, default: u64| {
            std::env::var(k)
                .ok()
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(default)
        };
        let timeout = Duration::from_secs(env_u64("LLM_TIMEOUT_SECS", 120));
        let http = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            // For streams: give up when the provider goes silent this long between chunks
            .read_timeout(timeout)
            .build()
            .expect("Failed to build the HTTP client");
        Self {
            http,
            db,
            secrets,
            max_retries: env_u64("LLM_MAX_RETRIES", 2) as u32,
            timeout,
        }
    }

    /// Tries the requested model, retrying temporary failures, then each of its fallbacks.
    /// `allowed` is the caller's model allowlist: fallbacks the key may not use are skipped.
    pub async fn chat(
        &self,
        req: Value,
        allowed: impl Fn(&str) -> bool,
    ) -> Result<Response, LlmError> {
        let model = req["model"]
            .as_str()
            .ok_or_else(|| LlmError::invalid_request("`model` is required"))?
            .to_string();
        if !req["messages"].is_array() {
            return Err(LlmError::invalid_request("`messages` must be an array"));
        }
        let stream = req["stream"].as_bool().unwrap_or(false);

        let mut queue = VecDeque::from([model]);
        let mut first = true;
        let mut last_err = None;
        while let Some(name) = queue.pop_front() {
            let is_first = std::mem::replace(&mut first, false);
            if !allowed(&name) {
                if is_first {
                    return Err(LlmError::model_not_allowed(&name));
                }
                tracing::warn!("skipping fallback {name}: not allowed for this key");
                continue;
            }
            let Some(d) = registry::find(&self.db, &self.secrets, &name).await? else {
                if is_first {
                    return Err(LlmError::model_not_found(&name));
                }
                tracing::warn!("skipping fallback {name}: not configured or disabled");
                continue;
            };
            if is_first {
                queue.extend(d.fallbacks.iter().cloned());
            }
            
            for attempt in 0..=self.max_retries {
                match providers::chat(&self.http, &d, &req, stream, self.timeout).await {
                    Ok(upstream) => return Ok(respond(&d, upstream, &req)),
                    Err(Failure{
                        retryable: true,
                        error,
                        retry_after,
                    }) => {
                        last_err = Some(error);
                        if attempt < self.max_retries {
                            let backoff = Duration::from_millis(500 * 2u64.pow(attempt));
                            let wait = retry_after.unwrap_or(backoff).min(MAX_BACKOFF);
                            tracing::warn!(
                                "{name} failed (attempt {}), retrying in {wait:?}",
                                attempt + 1
                            );
                            tokio::time::sleep(wait).await;
                        }
                    }
                     // The request itself is wrong: retrying or falling back won't help
                    Err(Failure { error, .. }) => return Err(error),
                }
            }
            if let Some(next) = queue.front() {
                tracing::warn!("{name} unavailable, falling back to {next}");
            }
        }
        Err(last_err.unwrap_or_else(|| LlmError::unavailable("No provider could serve this model")))
    }
}

/// Builds the caller's response. `d.model` is the model that actually answered,
/// which differs from the requested one after a fallback.
fn respond(d: &Deployment, upstream: Upstream, req: &Value) -> Response {
    match upstream {
        Upstream::Json(mut body) => {
            body["model"] = json!(d.model);
            Json(body).into_response()
        }
        Upstream::Stream(resp) => {
            let bytes = Box::pin(resp.bytes_stream());
            let body = match d.kind {
                // Already OpenAI-format SSE: pass it straight through
                ProviderKind::OpenAiCompatible => Body::from_stream(bytes),
                ProviderKind::Anthropic => {
                    let include_usage = req["stream_options"]["include_usage"]
                        .as_bool()
                        .unwrap_or(false);
                    let mut conv = anthropic::StreamConverter::new(&d.model, include_usage);
                    let chunks = sse::events(bytes)
                        .flat_map(move |ev| {
                            let out: Vec<Result<Bytes, reqwest::Error>> = match ev {
                                Ok(ev) => conv
                                    .convert(&ev)
                                    .into_iter()
                                    .map(|c| Ok(Bytes::from(format!("data: {c}\n\n"))))
                                    .collect(),
                                Err(e) => vec![Err(e)],
                            };
                            stream::iter(out)
                        })
                        .chain(stream::once(async {
                            Ok::<_, reqwest::Error>(Bytes::from_static(b"data: [DONE]\n\n"))
                        }));
                    Body::from_stream(chunks)
                }
            };
            Response::builder()
                .header(header::CONTENT_TYPE, "text/event-stream")
                .header(header::CACHE_CONTROL, "no-cache")
                .header("x-ullm-model", d.model.as_str())
                .body(body)
                .expect("static headers are valid")
        }
    }
}