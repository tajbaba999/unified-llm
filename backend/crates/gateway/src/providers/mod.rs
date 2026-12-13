//! One call to one provider, in that provider's format.
//! Retries and fallbacks are one level up, in [`crate::gateway`].

pub mod anthropic;
pub mod bedrock;
mod google;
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
    /// What the provider (or the network) said, for admins; callers get `error`
    pub detail: Option<String>,
}

impl Failure {
    fn fatal(error: LlmError) -> Self {
        Self {
            error,
            retryable: false,
            retry_after: None,
            detail: None,
        }
    }

    pub fn network(e: reqwest::Error) -> Self {
        tracing::warn!("provider request failed: {e}");
        let message = if e.is_timeout() {
            "The provider timed out"
        } else {
            "Could not reach the provider"
        };
        // reqwest's own message leaves out why, e.g. "Connection refused"
        let mut detail = e.to_string();
        let mut source = std::error::Error::source(&e);
        while let Some(s) = source {
            detail = format!("{detail}: {s}");
            source = s.source();
        }
        Self {
            error: LlmError::unavailable(message),
            retryable: true,
            retry_after: None,
            detail: Some(detail),
        }
    }
}

/// Takes Anthropic's request format: Anthropic itself, or Claude on Bedrock or Vertex
pub fn speaks_anthropic(d: &Deployment) -> bool {
    match d.kind {
        ProviderKind::Anthropic => true,
        ProviderKind::OpenAiCompatible => false,
        // ponytail: told by the model ID, so a Claude application-inference-profile ARN is missed
        ProviderKind::Bedrock => d.upstream_model.contains("anthropic."),
        ProviderKind::Vertex => d.upstream_model.starts_with("claude"),
    }
}

/// Where a provider serves OpenAI's API
fn openai_base(d: &Deployment) -> String {
    match d.kind {
        ProviderKind::Bedrock => format!("{}/openai/v1", d.base_url),
        ProviderKind::Vertex => format!("{}/endpoints/openapi", d.base_url),
        _ => d.base_url.clone(),
    }
}

/// The secret to send: the stored key, or for Vertex an access token minted with it
async fn credential(http: &Client, d: &Deployment) -> Result<Option<String>, Failure> {
    match (d.kind, d.api_key.as_deref()) {
        (ProviderKind::Vertex, Some(key)) => google::access_token(http, key).await.map(Some),
        (ProviderKind::Vertex, None) => Err(Failure::fatal(LlmError::unavailable(
            "Vertex AI needs a service-account key: ask an admin to add one to the provider",
        ))),
        _ => Ok(d.api_key.clone()),
    }
}

pub async fn chat(
    http: &Client,
    d: &Deployment,
    req: &Value,
    stream: bool,
    timeout: Duration,
) -> Result<Upstream, Failure> {
    let key = credential(http, d).await?;
    let key = key.as_deref();
    let builder = if !speaks_anthropic(d) {
        openai::chat_request(http, &openai_base(d), key, &d.upstream_model, req)
    } else if d.kind == ProviderKind::Anthropic {
        anthropic::chat_request(http, &d.base_url, key, &d.upstream_model, req)
            .map_err(Failure::fatal)?
    } else {
        let body = anthropic::to_request(req, &d.upstream_model).map_err(Failure::fatal)?;
        cloud_claude(http, d, key, body, stream, &HeaderMap::new())
    };
    let resp = send(d, builder, stream, timeout).await?;
    if stream {
        return Ok(Upstream::Stream(resp));
    }
    let body: Value = resp.json().await.map_err(Failure::network)?;
    Ok(Upstream::Json(if speaks_anthropic(d) {
        anthropic::from_response(&d.model, &body)
    } else {
        body
    }))
}

/// Claude on Bedrock or Vertex: Anthropic's body, but the model goes in the URL and the
/// cloud names its own `anthropic_version`
fn cloud_claude(
    http: &Client,
    d: &Deployment,
    key: Option<&str>,
    mut body: Value,
    stream: bool,
    headers: &HeaderMap,
) -> RequestBuilder {
    if let Some(fields) = body.as_object_mut() {
        fields.remove("model");
    }
    let beta = headers.get("anthropic-beta");
    let builder = if d.kind == ProviderKind::Bedrock {
        // Bedrock streams by URL, not by field, and takes betas in the body
        if let Some(fields) = body.as_object_mut() {
            fields.remove("stream");
        }
        body["anthropic_version"] = json!("bedrock-2023-05-31");
        if let Some(beta) = beta.and_then(|v| v.to_str().ok()) {
            let betas: Vec<&str> = beta
                .split(',')
                .map(str::trim)
                .filter(|b| !b.is_empty())
                .collect();
            body["anthropic_beta"] = json!(betas);
        }
        let action = if stream {
            "invoke-with-response-stream"
        } else {
            "invoke"
        };
        let model = bedrock::path_segment(&d.upstream_model);
        http.post(format!("{}/model/{model}/{action}", d.base_url))
    } else {
        body["anthropic_version"] = json!("vertex-2023-10-16");
        let action = if stream {
            "streamRawPredict"
        } else {
            "rawPredict"
        };
        let url = format!(
            "{}/publishers/anthropic/models/{}:{action}",
            d.base_url, d.upstream_model
        );
        match beta {
            Some(beta) => http.post(url).header("anthropic-beta", beta),
            None => http.post(url),
        }
    };
    let builder = builder.json(&body);
    match key {
        Some(k) => builder.bearer_auth(k),
        None => builder,
    }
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
    /// The request for logging integrations; uploaded files by name and size only
    pub fn for_log(&self) -> Value {
        match self {
            Payload::Json(v) => v.clone(),
            Payload::Form(parts) => {
                let field = |p: &Part| match &p.file_name {
                    Some(f) => json!(format!("[file {f}, {} bytes]", p.data.len())),
                    None => json!(String::from_utf8_lossy(&p.data)),
                };
                Value::Object(parts.iter().map(|p| (p.name.clone(), field(p))).collect())
            }
        }
    }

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
    let anthropic_api = speaks_anthropic(d);
    if anthropic_api && !api.anthropic {
        return Err(Failure::fatal(LlmError::invalid_request(format!(
            "Model `{}` is served through Anthropic's API, which has no /v1/{} endpoint",
            d.model, api.path
        ))));
    }
    let key = credential(http, d).await?;
    let key = key.as_deref();
    let streaming = payload.streaming();
    if anthropic_api && d.kind != ProviderKind::Anthropic {
        // ponytail: Bedrock and Vertex count tokens with their own request shapes; not mapped yet
        let (Payload::Json(body), true) = (payload, api.path == MESSAGES.path) else {
            return Err(Failure::fatal(LlmError::invalid_request(format!(
                "/v1/{} isn't available for Claude on Bedrock or Vertex",
                api.path
            ))));
        };
        let builder = cloud_claude(http, d, key, body.clone(), streaming, headers);
        return send(d, builder, streaming, timeout).await;
    }
    let base = match d.kind {
        ProviderKind::Anthropic => d.base_url.clone(),
        _ => openai_base(d),
    };
    let url = format!("{base}/{}", api.path);
    let builder = match payload {
        Payload::Json(req) => {
            let mut body = req.clone();
            body["model"] = json!(d.upstream_model);
            http.post(url).json(&body)
        }
        Payload::Form(parts) => http.post(url).multipart(form(parts, &d.upstream_model)?),
    };
    let builder = match d.kind {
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
        _ => match key {
            Some(k) => builder.bearer_auth(k),
            None => builder,
        },
    };
    send(d, builder, streaming, timeout).await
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

/// The Providers page's connection test: one tiny real request, so a bad key, URL or model
/// name shows up before callers hit it. `Err` is what went wrong, as the provider said it.
pub async fn check(http: &Client, d: &Deployment, timeout: Duration) -> Result<(), String> {
    // ponytail: embedding models told by name; speech, image and rerank models fail a chat
    let result = if d.upstream_model.contains("embed") {
        let payload = Payload::Json(json!({ "input": "test" }));
        forward(http, d, &EMBEDDINGS, &payload, &HeaderMap::new(), timeout)
            .await
            .map(drop)
    } else {
        let req = json!({ "messages": [{ "role": "user", "content": "Reply with OK." }] });
        chat(http, d, &req, false, timeout).await.map(drop)
    };
    result.map_err(|f| f.detail.unwrap_or(f.error.message))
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
    let said =
        crate::error::upstream_message(&body).unwrap_or_else(|| body.chars().take(300).collect());
    Err(Failure {
        error: LlmError::from_upstream(status.as_u16(), &body),
        retryable: status == 408 || status == 429 || status.is_server_error(),
        retry_after,
        detail: Some(format!("HTTP {status}: {said}")),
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
        async fn json_echo(uri: axum::http::Uri, h: HeaderMap, body: Bytes) -> Json<Value> {
            let h = |k: &str| h.get(k).map(|v| v.to_str().unwrap().to_string());
            Json(json!({
                "path": uri.path(),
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
                "/token",
                post(|| async {
                    Json(json!({ "access_token": "vertex-token", "expires_in": 3600 }))
                }),
            )
            .fallback(json_echo)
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

    #[tokio::test]
    async fn clouds_get_their_own_urls_bodies_and_auth() {
        let url = echo_server().await;
        let http = Client::new();
        let t = Duration::from_secs(5);
        let at = |kind, model: &str| Deployment {
            base_url: url.clone(),
            api_key: Some("bedrock-key".into()),
            upstream_model: model.into(),
            ..deployment(kind)
        };
        let echo = |r: Result<reqwest::Response, Failure>| async move {
            r.ok().unwrap().json::<Value>().await.unwrap()
        };
        let mut betas = HeaderMap::new();
        betas.insert("anthropic-beta", HeaderValue::from_static("b1, b2"));
        let streamed = Payload::Json(json!({ "model": "ours", "max_tokens": 5, "stream": true }));

        // Claude on Bedrock: model in the URL, streaming by URL, betas in the body, API-key bearer
        let claude = at(ProviderKind::Bedrock, "us.anthropic.claude-x-v1:0");
        let got = echo(forward(&http, &claude, &MESSAGES, &streamed, &betas, t).await).await;
        assert_eq!(
            got["path"],
            "/model/us.anthropic.claude-x-v1%3A0/invoke-with-response-stream"
        );
        assert_eq!(got["authorization"], "Bearer bedrock-key");
        assert_eq!(
            got["body"],
            json!({ "max_tokens": 5, "anthropic_version": "bedrock-2023-05-31", "anthropic_beta": ["b1", "b2"] })
        );
        let count = forward(&http, &claude, &COUNT_TOKENS, &streamed, &betas, t).await;
        assert_eq!(
            count.err().unwrap().error.status,
            reqwest::StatusCode::BAD_REQUEST
        );
        let embed = forward(&http, &claude, &EMBEDDINGS, &streamed, &betas, t).await;
        assert_eq!(
            embed.err().unwrap().error.status,
            reqwest::StatusCode::BAD_REQUEST
        );

        // Other Bedrock models: its OpenAI-compatible API
        let gpt = at(ProviderKind::Bedrock, "openai.gpt-oss-120b");
        let got = echo(forward(&http, &gpt, &RESPONSES, &streamed, &betas, t).await).await;
        assert_eq!(got["path"], "/openai/v1/responses");
        assert_eq!(got["body"]["model"], "openai.gpt-oss-120b");

        // Vertex: a token minted from the service-account key
        let key = json!({ "client_email": "vertex@test.iam", "token_uri": format!("{url}/token"),
                          "private_key": include_str!("testdata/throwaway-test-key.pem") });
        let vertex = |model: &str| Deployment {
            api_key: Some(key.to_string()),
            ..at(ProviderKind::Vertex, model)
        };
        let plain = Payload::Json(json!({ "model": "ours", "max_tokens": 5 }));
        let got = echo(
            forward(
                &http,
                &vertex("claude-x@2025"),
                &MESSAGES,
                &plain,
                &betas,
                t,
            )
            .await,
        )
        .await;
        assert_eq!(
            got["path"],
            "/publishers/anthropic/models/claude-x@2025:rawPredict"
        );
        assert_eq!(got["authorization"], "Bearer vertex-token");
        assert_eq!(got["anthropic-beta"], "b1, b2");
        assert_eq!(
            got["body"],
            json!({ "max_tokens": 5, "anthropic_version": "vertex-2023-10-16" })
        );
        let gemini = vertex("google/gemini-2.5-flash");
        let got = echo(forward(&http, &gemini, &EMBEDDINGS, &plain, &betas, t).await).await;
        assert_eq!(got["path"], "/endpoints/openapi/embeddings");
        assert_eq!(got["authorization"], "Bearer vertex-token");
        let no_key = Deployment {
            api_key: None,
            ..gemini
        };
        let failure = forward(&http, &no_key, &EMBEDDINGS, &plain, &betas, t)
            .await
            .err()
            .unwrap();
        assert!(!failure.retryable);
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

    #[tokio::test]
    async fn checks_say_what_the_provider_said() {
        use axum::{Json, Router, http::StatusCode, routing::post};
        let chat = |Json(req): Json<Value>| async move {
            match req["model"].as_str().unwrap_or_default() {
                "gpt-ok" => (
                    StatusCode::OK,
                    Json(json!({ "choices": [{ "message": { "content": "OK" } }] })),
                ),
                "gpt-locked" => (
                    StatusCode::FORBIDDEN,
                    Json(
                        json!({ "message": "You don't have access to the model with the specified model ID." }),
                    ),
                ),
                _ => (
                    StatusCode::NOT_FOUND,
                    Json(json!({ "error": { "message": "This is not a chat model" } })),
                ),
            }
        };
        let app = Router::new().route("/chat/completions", post(chat)).route(
            "/embeddings",
            post(|| async { Json(json!({ "data": [{ "embedding": [0.1] }] })) }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let check = |model: &str, base: &str| {
            let d = Deployment {
                kind: ProviderKind::OpenAiCompatible,
                base_url: base.into(),
                upstream_model: model.into(),
                ..deployment(ProviderKind::OpenAiCompatible)
            };
            async move { super::check(&Client::new(), &d, Duration::from_secs(5)).await }
        };

        assert_eq!(check("gpt-ok", &url).await, Ok(()));
        // Embedding models get an embeddings request, not a chat
        assert_eq!(check("text-embedding-3-small", &url).await, Ok(()));
        // The provider's own words, not the "ask an admin" message callers get
        let locked = check("gpt-locked", &url).await.unwrap_err();
        assert!(
            locked.contains("403") && locked.contains("don't have access"),
            "{locked}"
        );
        let typo = check("gpt-typo", &url).await.unwrap_err();
        assert!(
            typo.contains("404") && typo.contains("not a chat model"),
            "{typo}"
        );
        // Nothing listening: why it couldn't connect
        let down = check("gpt-ok", "http://127.0.0.1:1").await.unwrap_err();
        assert!(down.to_lowercase().contains("connect"), "{down}");
    }
}
