//! One call to one provider, in that provider's format.
//! Retries and fallbacks are one level up, in [`crate::gateway`].

pub mod anthropic;
mod openai;

use std::time::Duration;

use axum::http::headers;
use request::Client;
use serde_json::Value;
use ullm_core::llm::Provider;

use create::{error::LlmError, registry::Deployment};

/// A successful reply. JSON is already in OpenAI's format; streams are converted by the caller.
pub enum Upstream{
    Json(Value),
    Stream(request::Response),
}

/// Why an attempt failed, and whether trying again could help.
pub struct Failure {
    pub error: LlmError,
    pub retryable: bool,
    /// From the provider's `Retry-After` header
    pub retry_after: Option<Duration>,
}

impl Failure {
    fn fatal(error: LlmError) -> Self{
        Self{
            error,
            retryable: false,
            retry_after: None,
        }
    }

    fn network(e: request::Error) -> Self{
        tracing::warn!("provider request failed: {e}");
         let message = if e.is_timeout() {
            "The provider timed out"
        } else {
            "Could not reach the provider"
        };
        Self {
            error: LlmError::unavailable(message),
            retryable: true,
            retry_after: None,
        }
    }
}

//One attempt at a chat completion
pub async fn chat(http: &Client, d: &Deployment, req: &Value, stream: bool, timeout: Duration) -> Result<Upstream, Failure> {
    let key = d.api_key.as_deref();
    let builder = match d.kind {
        ProviderKind::OpenAiCompatible => {
            openai::chat_request(http, &d.base_url, key, &d.upstream_model, req)
        }
        ProviderKind::Anthropic => {
            anthropic::chat_request(http, &d.base_url, key, &d.upstream_model, req)
                .map_err(Failure::fatal)?
        }
    };

    // Whole-request timeout only when not streaming; streams rely on the client's read timeout
    let builder = if stream {
        builder
    } else {
        builder.timeout(timeout)
    };

    let asap = builder.send().await.map_err(Failure::network)?;
    let status = resp.status();
    if !status.is_success() {
        let retry_after = resp
        .headers()
        .get(header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok()?.parse().ok())
        .map(Duration::from_secs);

        let body = resp.text().await.unwrap_or_default();
            tracing::warn!(provider = %d.provider, %status, "provider error: {body}");
            return Err(Failure {
                error: LlmError::from_upstream(status.as_u16(), &body),
                retryable: status == 408 || status == 429 || status.is_server_error(),
                retry_after,
        });
    }
    if stream {
        return Ok(Upstream::Stream(resp));
    }
    let body: Value = resp.json().await.map_err(Failure::network)?;
        Ok(Upstream::Json(match d.kind {
            ProviderKind::Anthropic => anthropic::from_response(&d.model, &body),
            ProviderKind::OpenAiCompatible => body,
    }))
}


