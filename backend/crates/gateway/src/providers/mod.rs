//! One call to one provider, in that provider's format.
//! Retries and fallbacks are one level up, in [`crate::gateway`].

pub mod anthropic;
mod openai;

use std::time::Duration;

use bytes::Bytes;
use reqwest::{
    Client, RequestBuilder,
    header::{self, HeaderMap, HeaderValue},
    multipart::{self, Form},
};
use serde_json::{Value, json};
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

    pub fn network(e: reqwest::Error) -> Self {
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
    let resp = send(d, builder, stream, timeout).await?;
    if stream {
        return Ok(Upstream::Stream(resp));
    }
    let body: Value = resp.json().await.map_err(Failure::network)?;
    Ok(Upstream::Json(match d.kind {
        ProviderKind::Anthropic => anthropic::from_response(&d.model, &body),
        ProviderKind::OpenAiCompatible => body,
    }))
}

/// A provider API passed through as is: `path` under the provider's base URL.
pub struct Api {
    pub path: &'static str,
    /// Anthropic has it (its own API); OpenAI-compatible providers get every API
    pub anthropic: bool,
}

const fn api(path: &'static str, anthropic: bool) -> Api {
    Api { path, anthropic }
}

pub const EMBEDDINGS: Api = api("embeddings", false);
pub const MESSAGES: Api = api("messages", true);
pub const COUNT_TOKENS: Api = api("messages/count_tokens", true);
pub const RESPONSES: Api = api("responses", false);
pub const IMAGE_GENERATIONS: Api = api("images/generations", false);
pub const IMAGE_EDITS: Api = api("images/edits", false);
pub const SPEECH: Api = api("audio/speech", false);
pub const TRANSCRIPTIONS: Api = api("audio/transcriptions", false);
pub const TRANSLATIONS: Api = api("audio/translations", false);
pub const RERANK: Api = api("rerank", false);
pub const MODERATIONS: Api = api("moderations", false);

/// A request body to pass through: JSON, or a multipart form (file uploads)
pub enum Payload {
    Json(Value),
    Form(Vec<Part>),
}

pub struct Part {
    pub name: String,
    pub file_name: Option<String>,
    pub content_type: Option<String>,
    pub data: Bytes,
}

impl Payload {
    pub fn model(&self) -> Option<String> {
        match self {
            Payload::Json(v) => v["model"].as_str().map(str::to_string),
            Payload::Form(parts) => parts
                .iter()
                .find(|p| p.name == "model")
                .and_then(|p| String::from_utf8(p.data.to_vec()).ok()),
        }
    }

    pub fn streaming(&self) -> bool {
        match self {
            Payload::Json(v) => v["stream"] == true,
            Payload::Form(parts) => parts.iter().any(|p| p.name == "stream" && p.data == "true"),
        }
    }
}

/// One call to `api`, with only `model` changed to the provider's name for it. Anthropic gets
/// the caller's `anthropic-version` and `anthropic-beta` headers.
pub async fn forward(
    http: &Client,
    d: &Deployment,
    api: &Api,
    payload: &Payload,
    headers: &HeaderMap,
    timeout: Duration,
) -> Result<reqwest::Response, Failure> {
    if d.kind == ProviderKind::Anthropic && !api.anthropic {
        return Err(Failure::fatal(LlmError::invalid_request(format!(
            "Model `{}` is served by Anthropic, which has no /v1/{} API",
            d.model, api.path
        ))));
    }
    let url = format!("{}/{}", d.base_url, api.path);
    let builder = match payload {
        Payload::Json(req) => {
            let mut body = req.clone();
            body["model"] = json!(d.upstream_model);
            http.post(url).json(&body)
        }
        Payload::Form(parts) => http.post(url).multipart(form(parts, &d.upstream_model)?),
    };
    let key = d.api_key.as_deref();
    let builder = match d.kind {
        ProviderKind::OpenAiCompatible => match key {
            Some(k) => builder.bearer_auth(k),
            None => builder,
        },
        ProviderKind::Anthropic => {
            let version = headers
                .get("anthropic-version")
                .cloned()
                .unwrap_or(HeaderValue::from_static(anthropic::API_VERSION));
            let mut b = builder.header("anthropic-version", version);
            if let Some(beta) = headers.get("anthropic-beta") {
                b = b.header("anthropic-beta", beta);
            }
            match key {
                Some(k) => b.header("x-api-key", k),
                None => b,
            }
        }
    };
    send(d, builder, payload.streaming(), timeout).await
}

fn form(parts: &[Part], model: &str) -> Result<Form, Failure> {
    let mut form = Form::new();
    for p in parts {
        if p.name == "model" {
            form = form.text("model", model.to_string());
            continue;
        }
        let mut part = multipart::Part::bytes(p.data.to_vec());
        if let Some(f) = &p.file_name {
            part = part.file_name(f.clone());
        }
        if let Some(ct) = &p.content_type {
            part = part.mime_str(ct).map_err(|_| {
                Failure::fatal(LlmError::invalid_request(format!(
                    "`{}` has an invalid content type",
                    p.name
                )))
            })?;
        }
        form = form.part(p.name.clone(), part);
    }
    Ok(form)
}

/// Sends one request; a non-2xx reply becomes a `Failure`, retryable when it's temporary.
async fn send(
    d: &Deployment,
    builder: RequestBuilder,
    stream: bool,
    timeout: Duration,
) -> Result<reqwest::Response, Failure> {
    // Whole-request timeout only when not streaming; streams rely on the client's read timeout
    let builder = if stream {
        builder
    } else {
        builder.timeout(timeout)
    };
    let resp = builder.send().await.map_err(Failure::network)?;
    let status = resp.status();
    if status.is_success() {
        return Ok(resp);
    }
    let retry_after = resp
        .headers()
        .get(header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok()?.parse().ok())
        .map(Duration::from_secs);
    let body = resp.text().await.unwrap_or_default();
    tracing::warn!(provider = %d.provider, %status, "provider error: {body}");
    Err(Failure {
        error: LlmError::from_upstream(status.as_u16(), &body),
        retryable: status == 408 || status == 429 || status.is_server_error(),
        retry_after,
    })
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
    async fn openai_apis_reject_anthropic_without_calling_out() {
        let d = deployment(ProviderKind::Anthropic);
        let req = Payload::Json(json!({ "model": "m", "input": "hi" }));
        let failure = forward(
            &Client::new(),
            &d,
            &EMBEDDINGS,
            &req,
            &HeaderMap::new(),
            Duration::from_secs(1),
        )
        .await
        .expect_err("Anthropic has no embeddings API");
        assert_eq!(failure.error.status, reqwest::StatusCode::BAD_REQUEST);
        assert!(!failure.retryable, "a config error must not be retried");
    }

    /// A fake provider that echoes what it received
    async fn echo_server() -> String {
        use axum::{Json, extract::Multipart, routing::post};
        async fn json_echo(h: HeaderMap, body: Bytes) -> Json<Value> {
            let h = |k: &str| h.get(k).map(|v| v.to_str().unwrap().to_string());
            Json(json!({
                "authorization": h("authorization"), "x-api-key": h("x-api-key"),
                "anthropic-version": h("anthropic-version"), "anthropic-beta": h("anthropic-beta"),
                "body": serde_json::from_slice::<Value>(&body).unwrap(),
            }))
        }
        async fn form_echo(mut form: Multipart) -> Json<Value> {
            let mut out = serde_json::Map::new();
            while let Some(f) = form.next_field().await.unwrap() {
                let name = f.name().unwrap().to_string();
                let meta = json!([f.file_name(), f.content_type()]);
                let text = String::from_utf8(f.bytes().await.unwrap().to_vec()).unwrap();
                out.insert(name, json!([meta, text]));
            }
            Json(Value::Object(out))
        }
        let app = axum::Router::new()
            .route("/messages", post(json_echo))
            .route("/responses", post(json_echo))
            .route("/audio/transcriptions", post(form_echo))
            .route(
                "/rerank",
                post(|| async {
                    (
                        axum::http::StatusCode::TOO_MANY_REQUESTS,
                        [("retry-after", "3")],
                        "{}",
                    )
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        url
    }

    #[tokio::test]
    async fn forward_sends_each_provider_what_it_expects() {
        let url = echo_server().await;
        let at = |kind| Deployment {
            base_url: url.clone(),
            api_key: Some("sk-test".into()),
            upstream_model: "upstream".into(),
            ..deployment(kind)
        };
        let http = Client::new();
        let t = Duration::from_secs(5);
        let req = Payload::Json(json!({ "model": "ours", "max_tokens": 5 }));
        let echo = |r: reqwest::Response| async move { r.json::<Value>().await.unwrap() };

        // Anthropic: x-api-key, a default version, the caller's beta flags
        let mut headers = HeaderMap::new();
        headers.insert("anthropic-beta", HeaderValue::from_static("beta-1"));
        let got = echo(
            forward(
                &http,
                &at(ProviderKind::Anthropic),
                &MESSAGES,
                &req,
                &headers,
                t,
            )
            .await
            .ok()
            .unwrap(),
        )
        .await;
        assert_eq!(got["x-api-key"], "sk-test");
        assert_eq!(got["anthropic-version"], anthropic::API_VERSION);
        assert_eq!(got["anthropic-beta"], "beta-1");
        assert_eq!(got["body"], json!({ "model": "upstream", "max_tokens": 5 }));

        // OpenAI-compatible: a bearer token and nothing Anthropic's
        let openai = at(ProviderKind::OpenAiCompatible);
        let got = echo(
            forward(&http, &openai, &RESPONSES, &req, &headers, t)
                .await
                .ok()
                .unwrap(),
        )
        .await;
        assert_eq!(got["authorization"], "Bearer sk-test");
        assert!(got["anthropic-beta"].is_null() && got["x-api-key"].is_null());

        // A form keeps its file and gets the provider's model name
        let form = Payload::Form(vec![
            Part {
                name: "model".into(),
                file_name: None,
                content_type: None,
                data: Bytes::from_static(b"ours"),
            },
            Part {
                name: "file".into(),
                file_name: Some("a.wav".into()),
                content_type: Some("audio/wav".into()),
                data: Bytes::from_static(b"RIFF"),
            },
        ]);
        let got = echo(
            forward(&http, &openai, &TRANSCRIPTIONS, &form, &headers, t)
                .await
                .ok()
                .unwrap(),
        )
        .await;
        assert_eq!(got["model"], json!([[null, null], "upstream"]));
        assert_eq!(got["file"], json!([["a.wav", "audio/wav"], "RIFF"]));

        // A 429 is retryable, after the provider's Retry-After
        let failure = forward(&http, &openai, &RERANK, &req, &headers, t)
            .await
            .err()
            .unwrap();
        assert!(failure.retryable);
        assert_eq!(failure.retry_after, Some(Duration::from_secs(3)));
    }

    #[test]
    fn payload_model_and_stream() {
        let part = |name: &str, data: &'static str| Part {
            name: name.into(),
            file_name: None,
            content_type: None,
            data: Bytes::from_static(data.as_bytes()),
        };
        let form = Payload::Form(vec![
            part("model", "openai/whisper"),
            part("stream", "true"),
        ]);
        assert_eq!(form.model().as_deref(), Some("openai/whisper"));
        assert!(form.streaming());
        let req = Payload::Json(json!({ "model": "m", "stream": false }));
        assert_eq!(
            (req.model().as_deref(), req.streaming()),
            (Some("m"), false)
        );
    }
}
