//! One call to one provider, in that provider's format.
//! Retries and fallbacks are one level up, in [`crate::gateway`].

pub mod anthropic;
mod openai;

use std::time::Duration;

use reqwest::{Client, header};
use serde_json::Value;
use ullm_core::llm::ProviderKind;

use crate::{error::LlmError, registry::Deployment};

/// A successful reply. JSON is already in OpenAI's format; streams are converted by the caller.
pub enum Upstream {
    Json(Value),
    Stream(reqwest::Response),
}

pub struct Failure {
    pub error: LlmError,
    pub retryable: bool,
    /// From the provider's `Retry-After` header
    pub retry_after: Option<Duration>,
}

impl Failure {
    fn fatal(error: LlmError) -> Self {
        Self {
            error,
            retryable: false,
            retry_after: None,
        }
    }

    fn network(e: reqwest::Error) -> Self {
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

pub async fn chat(
    http: &Client,
    d: &Deployment,
    req: &Value,
    stream: bool,
    timeout: Duration,
) -> Result<Upstream, Failure> {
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

    let resp = builder.send().await.map_err(Failure::network)?;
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

/// One embeddings call. Always OpenAI's `/embeddings` format (never streamed). Anthropic has
/// no embeddings API, so a model pointed at it is a configuration error, not a retryable one.
pub async fn embeddings(
    http: &Client,
    d: &Deployment,
    req: &Value,
    timeout: Duration,
) -> Result<Value, Failure> {
    let builder = match d.kind {
        ProviderKind::OpenAiCompatible => openai::embeddings_request(
            http,
            &d.base_url,
            d.api_key.as_deref(),
            &d.upstream_model,
            req,
        ),
        ProviderKind::Anthropic => {
            return Err(Failure::fatal(LlmError::invalid_request(format!(
                "Model `{}` is served by Anthropic, which has no embeddings API",
                d.model
            ))));
        }
    };

    let resp = builder
        .timeout(timeout)
        .send()
        .await
        .map_err(Failure::network)?;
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
    resp.json().await.map_err(Failure::network)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::Deployment;

    fn deployment(kind: ProviderKind) -> Deployment {
        Deployment {
            deployment_id: 1,
            model: "m".into(),
            provider: "p".into(),
            kind,
            // Unreachable on purpose: the Anthropic branch must return before any network call.
            base_url: "http://127.0.0.1:1".into(),
            api_key: None,
            upstream_model: "m".into(),
            weight: 1,
            input_cost_per_mtok: None,
            output_cost_per_mtok: None,
        }
    }

    #[tokio::test]
    async fn embeddings_reject_anthropic_without_calling_out() {
        let d = deployment(ProviderKind::Anthropic);
        let req = serde_json::json!({ "model": "m", "input": "hi" });
        let failure = embeddings(&Client::new(), &d, &req, Duration::from_secs(1))
            .await
            .expect_err("Anthropic has no embeddings API");
        assert_eq!(failure.error.status, reqwest::StatusCode::BAD_REQUEST);
        assert!(!failure.retryable, "a config error must not be retried");
    }
}
