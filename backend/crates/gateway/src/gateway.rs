//! Sends a request to the model's provider, with retries and the model's fallbacks,
//! then records what it cost (spend, tokens-per-minute, Prometheus, and a `request_events` row).

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    Json,
    body::Body,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use bytes::Bytes;
use futures_util::{StreamExt, stream};
use redis::aio::ConnectionManager;
use reqwest::Client;
use serde_json::{Value, json};
use sqlx::PgPool;
use ullm_core::{crypto::SecretBox, llm::ProviderKind};

use crate::{
    auth::KeyContext,
    cache::{self, Cache, Control},
    error::LlmError,
    events,
    export::{self, Entry, Exporter},
    limits::{InFlight, RateLimiter},
    metrics::Metrics,
    providers::{self, Api, Failure, Payload, Upstream, anthropic, bedrock},
    registry::{self, Deployment},
    spend, sse,
};

/// Longest wait between retries, whatever `Retry-After` asks for
const MAX_BACKOFF: Duration = Duration::from_secs(10);

pub struct Gateway {
    http: Client,
    db: PgPool,
    secrets: Arc<SecretBox>,
    limiter: Arc<RateLimiter>,
    metrics: Arc<Metrics>,
    max_retries: u32,
    /// Seconds to bench a deployment after it exhausts its retries
    cooldown_secs: i64,
    timeout: Duration,
    cache: Cache,
    /// Logging integrations (Langfuse, Datadog, OpenTelemetry), when any are set up
    export: Option<Arc<Exporter>>,
    /// Keep prompts and replies (Logs page, integrations); off with `LOG_MESSAGES=false`
    log_messages: bool,
}

/// Everything needed to record a finished request, owned so it can move into a stream that
/// outlives the request handler. Cheap to clone (a pool handle and two `Arc`s).
#[derive(Clone)]
struct Recorder {
    db: PgPool,
    limiter: Arc<RateLimiter>,
    metrics: Arc<Metrics>,
    key_id: Option<i64>,
    user_id: Option<i32>,
    team_id: Option<i64>,
    end_user: Option<String>,
    tags: Vec<String>,
    /// Holds the key's parallel-request slot until the response (or stream) is done
    _in_flight: Option<Arc<InFlight>>,
    export: Option<Arc<Exporter>>,
    /// Whether prompts and replies are kept
    messages: bool,
    /// The API and the request, as the Logs page and integrations get them
    input: Option<Arc<(String, Value)>>,
}

impl Recorder {
    fn new(gw: &Gateway, key: &KeyContext) -> Self {
        Self {
            db: gw.db.clone(),
            limiter: gw.limiter.clone(),
            metrics: gw.metrics.clone(),
            key_id: key.key_id,
            user_id: key.user_id,
            team_id: key.team_id,
            end_user: key.end_user.clone(),
            tags: key.tags.clone(),
            _in_flight: key.in_flight.clone(),
            export: gw.export.clone(),
            messages: gw.log_messages,
            input: None,
        }
    }

    /// Keeps the API and, unless `LOG_MESSAGES=false`, the request
    fn with_input(mut self, api: &str, input: impl FnOnce() -> Value) -> Self {
        let input = if self.messages {
            export::shrink(input())
        } else {
            Value::Null
        };
        self.input = Some(Arc::new((api.to_string(), input)));
        self
    }

    /// Whether to put the reply together for keeping
    fn logs(&self) -> bool {
        self.messages
    }

    /// `metric_model` is the catalog name (bounded) for Prometheus labels; `event_model` is the
    /// raw request value (unbounded) stored only in the DB row. They differ for unknown models.
    #[allow(clippy::too_many_arguments)]
    fn record(
        &self,
        event_model: &str,
        metric_model: &str,
        provider: &str,
        status: &str,
        status_code: i32,
        prompt: u64,
        completion: u64,
        in_cost: Option<f64>,
        out_cost: Option<f64>,
        latency_ms: u64,
        streaming: bool,
        // The reply (`null` if not kept), or what went wrong
        result: Result<Value, &str>,
    ) {
        let cost = spend::cost(in_cost, out_cost, prompt, completion);
        spend::record_ids(
            self.db.clone(),
            self.key_id,
            self.user_id,
            self.team_id,
            event_model,
            cost,
        );

        let total = prompt + completion;
        if let Some(id) = self.key_id {
            self.limiter.add_tokens(&format!("key:{id}"), total);
        }
        if let Some(id) = self.team_id {
            self.limiter.add_tokens(&format!("team:{id}"), total);
        }

        self.metrics.observe(
            metric_model,
            provider,
            status,
            prompt,
            completion,
            cost,
            latency_ms as f64 / 1000.0,
        );
        let (output, error) = match result {
            Ok(output) if self.messages => (export::shrink(output), None),
            Ok(_) => (Value::Null, None),
            Err(e) => (Value::Null, Some(e.to_string())),
        };
        let (api, input) = self.input.as_deref().cloned().unwrap_or_default();
        events::record(
            self.db.clone(),
            events::Event {
                key_id: self.key_id,
                user_id: self.user_id,
                team_id: self.team_id,
                model: event_model,
                provider,
                status,
                status_code,
                prompt_tokens: prompt,
                completion_tokens: completion,
                cost_usd: cost,
                latency_ms,
                streaming,
                end_user: self.end_user.as_deref(),
                tags: &self.tags,
                api: &api,
                request: &input,
                response: &output,
                error: error.as_deref(),
            },
        );

        if let Some(export) = &self.export {
            let ids = ullm_core::tokens::random_token();
            export.send(Entry {
                id: ids[..32].into(),
                span: ids[32..48].into(),
                api,
                model: event_model.into(),
                provider: provider.into(),
                status: status.into(),
                status_code,
                prompt_tokens: prompt,
                completion_tokens: completion,
                cost_usd: cost,
                latency_ms,
                streaming,
                key_id: self.key_id,
                user_id: self.user_id,
                team_id: self.team_id,
                end_user: self.end_user.clone(),
                tags: self.tags.clone(),
                input,
                output,
                error,
                end: chrono::Utc::now(),
            });
        }
    }

    /// A failed request (no tokens, no cost). `metric_model` is "unknown" when the requested
    /// model isn't in the catalog, so arbitrary input can't blow up Prometheus cardinality.
    fn fail(
        &self,
        event_model: &str,
        metric_model: &str,
        provider: &str,
        status: StatusCode,
        latency_ms: u64,
        error: &str,
    ) {
        let code = status.as_u16();
        self.record(
            event_model,
            metric_model,
            provider,
            &format!("error_{code}"),
            code as i32,
            0,
            0,
            None,
            None,
            latency_ms,
            false,
            Err(error),
        );
    }
}

impl Gateway {
    pub fn new(
        db: PgPool,
        secrets: Arc<SecretBox>,
        limiter: Arc<RateLimiter>,
        metrics: Arc<Metrics>,
        redis: Option<ConnectionManager>,
    ) -> Self {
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
            limiter,
            metrics,
            max_retries: env_u64("LLM_MAX_RETRIES", 2) as u32,
            cooldown_secs: env_u64("LLM_COOLDOWN_SECS", 30) as i64,
            timeout,
            cache: Cache::new(redis, env_u64("LLM_CACHE_TTL_SECS", 0)),
            export: Exporter::from_env().map(Arc::new),
            log_messages: std::env::var("LOG_MESSAGES").map_or(true, |v| v.trim() != "false"),
        }
    }

    /// Chat completions, from the response cache when it's on and holds this exact request.
    pub async fn chat(&self, mut req: Value, key: &KeyContext) -> Result<Response, LlmError> {
        match self.cache.control(&mut req) {
            Some(ctl) => {
                self.cached("chat", req, key, ctl, |req| self.chat_uncached(req, key))
                    .await
            }
            None => self.chat_uncached(req, key).await,
        }
    }

    /// Embeddings, from the response cache when it's on and holds this exact request.
    pub async fn embeddings(&self, mut req: Value, key: &KeyContext) -> Result<Response, LlmError> {
        if req["input"].is_null() {
            return Err(LlmError::invalid_request("`input` is required"));
        }
        let none = HeaderMap::new();
        let call = |req| self.proxy(&providers::EMBEDDINGS, Payload::Json(req), &none, key);
        match self.cache.control(&mut req) {
            Some(ctl) => self.cached("embeddings", req, key, ctl, call).await,
            None => call(req).await,
        }
    }

    /// Any other API (`providers::Api`): the request goes to the provider as is, with only
    /// `model` changed, and its reply comes back the same way.
    pub async fn proxy(
        &self,
        api: &Api,
        payload: Payload,
        headers: &HeaderMap,
        key: &KeyContext,
    ) -> Result<Response, LlmError> {
        let started = Instant::now();
        let model = payload
            .model()
            .ok_or_else(|| LlmError::invalid_request("`model` is required"))?;
        let rec = Recorder::new(self, key).with_input(api.path, || payload.for_log());
        let (rec, payload) = (&rec, &payload);
        self.route(&model, key, rec, started, |d| async move {
            let resp =
                providers::forward(&self.http, &d, api, payload, headers, self.timeout).await?;
            relay(rec, &d, resp, started).await
        })
        .await
    }

    /// Asks a moderation model about `texts` for a guardrail. As the gateway, so the key's model
    /// list doesn't apply, but recorded against the key.
    pub(crate) async fn moderate(
        &self,
        model: String,
        texts: Vec<String>,
        key: &KeyContext,
    ) -> Result<Value, LlmError> {
        let started = Instant::now();
        let body = json!({ "model": model, "input": texts });
        let rec = &Recorder::new(self, key).with_input("moderations", || body.clone());
        let payload = &Payload::Json(body);
        let none = &HeaderMap::new();
        let api = &providers::MODERATIONS;
        let resp = self
            .route(
                &model,
                &KeyContext::master(),
                rec,
                started,
                |d| async move {
                    let resp = providers::forward(&self.http, &d, api, payload, none, self.timeout)
                        .await?;
                    relay(rec, &d, resp, started).await
                },
            )
            .await?;
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .map_err(LlmError::internal)?;
        serde_json::from_slice(&body).map_err(LlmError::internal)
    }

    /// The Providers page's test: every model on provider `id` at once, not logged or charged
    pub(crate) async fn test_provider(&self, id: i64) -> Result<Vec<ModelCheck>, LlmError> {
        let deployments = registry::on_provider(&self.db, &self.secrets, id).await?;
        let checks = deployments.iter().map(|d| async move {
            let started = Instant::now();
            let result = providers::check(&self.http, d, self.timeout).await;
            ModelCheck {
                model: d.upstream_model.clone(),
                latency_ms: elapsed_ms(started),
                error: result.err(),
            }
        });
        Ok(futures_util::future::join_all(checks).await)
    }

    /// A request a guardrail refused, for the Logs page and logging integrations
    pub(crate) fn refused(&self, key: &KeyContext, req: &Value, error: &LlmError) {
        let model = req["model"].as_str().unwrap_or_default();
        // Not what it said: it was blocked for a reason (a card number, say)
        Recorder::new(self, key)
            .with_input("guardrails", || Value::Null)
            .fail(model, "unknown", "-", error.status, 0, &error.message);
    }

    /// Serves a stored response, or calls `call` and stores what it returns.
    async fn cached<F, Fut>(
        &self,
        endpoint: &str,
        req: Value,
        key: &KeyContext,
        ctl: Control,
        call: F,
    ) -> Result<Response, LlmError>
    where
        F: FnOnce(Value) -> Fut,
        Fut: Future<Output = Result<Response, LlmError>>,
    {
        let started = Instant::now();
        let model = req["model"].as_str().unwrap_or_default().to_string();
        // A hit skips the checks in `call`, so a key only reads models it may use (allowlist and
        // per-model budget) and that are still enabled; otherwise `call` returns the error
        if key.may_use(&model).is_err() {
            return call(req).await;
        }
        let cache_key = cache::key(endpoint, &req);
        if ctl.read
            && let Some(body) = self.cache.get(&cache_key).await
            && self.still_enabled(&model).await
        {
            // No provider call: no cost, and no tokens against TPM
            let api = if endpoint == "chat" {
                "chat/completions"
            } else {
                endpoint
            };
            let rec = Recorder::new(self, key).with_input(api, || req.clone());
            let output = match rec.logs() {
                true => serde_json::from_slice(&body).unwrap_or_default(),
                false => Value::Null,
            };
            rec.record(
                &model,
                &model,
                "cache",
                "success",
                200,
                0,
                0,
                None,
                None,
                elapsed_ms(started),
                false,
                Ok(output),
            );
            return Ok(cache::hit(body));
        }

        let resp = call(req).await?;
        if resp.status() != StatusCode::OK {
            return Ok(resp);
        }
        let (mut parts, body) = resp.into_parts();
        let body = axum::body::to_bytes(body, usize::MAX)
            .await
            .map_err(LlmError::internal)?;
        if ctl.write {
            self.cache.put(cache_key, body.clone(), ctl.ttl_secs);
        }
        parts
            .headers
            .insert(cache::HEADER, HeaderValue::from_static("miss"));
        Ok(Response::from_parts(parts, Body::from(body)))
    }

    /// Before serving a cache hit: is the model still on? Only a definite "no" refuses the hit;
    /// a failed check is logged and the hit served (the key was just authenticated, so the
    /// database is up and this is rare).
    async fn still_enabled(&self, model: &str) -> bool {
        registry::is_enabled(&self.db, model)
            .await
            .unwrap_or_else(|e| {
                tracing::warn!(
                    "checking that {model} is enabled for a cache hit failed: {}",
                    e.message
                );
                true
            })
    }

    /// Tries the requested model, retrying temporary failures, then each of its fallbacks.
    async fn chat_uncached(&self, mut req: Value, key: &KeyContext) -> Result<Response, LlmError> {
        let started = Instant::now();
        let rec = Recorder::new(self, key);
        let model = req["model"]
            .as_str()
            .ok_or_else(|| LlmError::invalid_request("`model` is required"))?
            .to_string();
        if !req["messages"].is_array() {
            return Err(LlmError::invalid_request("`messages` must be an array"));
        }
        let stream = req["stream"].as_bool().unwrap_or(false);
        // Whether the caller wants a usage chunk in the streamed output (vs. us needing it only
        // for cost tracking). We force usage on upstream for OpenAI and hide it again if unwanted.
        let client_wants_usage = req["stream_options"]["include_usage"]
            .as_bool()
            .unwrap_or(false);
        if stream {
            req["stream_options"] = json!({ "include_usage": true });
        }

        let rec = rec.with_input("chat/completions", || req.clone());
        let (rec, req) = (&rec, &req);
        self.route(&model, key, rec, started, |d| async move {
            let upstream = providers::chat(&self.http, &d, req, stream, self.timeout).await?;
            Ok(respond(rec, &d, upstream, started, client_wants_usage))
        })
        .await
    }

    /// Tries `model`, retrying temporary failures, then each of its fallbacks. `call` is one
    /// attempt at one deployment; on success it builds the reply and records its cost.
    /// It gets its own copy of the deployment: a borrowed one makes the future non-`Send`.
    async fn route<F, Fut>(
        &self,
        model: &str,
        key: &KeyContext,
        rec: &Recorder,
        started: Instant,
        call: F,
    ) -> Result<Response, LlmError>
    where
        F: Fn(Deployment) -> Fut,
        Fut: Future<Output = Result<Response, Failure>>,
    {
        let mut queue = VecDeque::from([model.to_string()]);
        let mut first = true;
        let mut last_err = None;
        while let Some(name) = queue.pop_front() {
            let is_first = std::mem::replace(&mut first, false);
            // Not allowed, or its per-model budget is used up
            if let Err(e) = key.may_use(&name) {
                if is_first {
                    rec.fail(
                        &name,
                        "unknown",
                        "-",
                        e.status,
                        elapsed_ms(started),
                        &e.message,
                    );
                    return Err(e);
                }
                tracing::warn!("skipping fallback {name}: {}", e.message);
                continue;
            }
            let Some(resolved) = registry::find(&self.db, &self.secrets, &name).await? else {
                if is_first {
                    let e = LlmError::model_not_found(&name);
                    rec.fail(
                        &name,
                        "unknown",
                        "-",
                        e.status,
                        elapsed_ms(started),
                        &e.message,
                    );
                    return Err(e);
                }
                tracing::warn!("skipping fallback {name}: not configured or disabled");
                continue;
            };
            if is_first {
                queue.extend(resolved.fallbacks.iter().cloned());
            }

            // Load-balance across this model's deployments; a deployment that exhausts its
            // retries is benched (cooldown) and we move on to the next one.
            for d in registry::order(&resolved.deployments) {
                for attempt in 0..=self.max_retries {
                    match call(d.clone()).await {
                        Ok(resp) => return Ok(resp),
                        Err(Failure {
                            retryable: true,
                            error,
                            retry_after,
                            ..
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
                            } else {
                                registry::cooldown(
                                    self.db.clone(),
                                    d.deployment_id,
                                    self.cooldown_secs,
                                );
                            }
                        }
                        // The request itself is wrong: retrying or falling back won't help
                        Err(Failure { error, .. }) => {
                            rec.fail(
                                model,
                                &d.model,
                                &d.provider,
                                error.status,
                                elapsed_ms(started),
                                &error.message,
                            );
                            return Err(error);
                        }
                    }
                }
            }
            if let Some(next) = queue.front() {
                tracing::warn!("{name} unavailable, falling back to {next}");
            }
        }
        let err =
            last_err.unwrap_or_else(|| LlmError::unavailable("No provider could serve this model"));
        rec.fail(
            model,
            model,
            "-",
            err.status,
            elapsed_ms(started),
            &err.message,
        );
        Err(err)
    }
}

fn elapsed_ms(since: Instant) -> u64 {
    since.elapsed().as_millis() as u64
}

/// Passes a provider's reply on and records its cost. JSON is read whole (for `usage`, and to
/// show our model name); event streams go through untouched while their usage is read on the
/// way; anything else (audio, plain text) goes through as is.
async fn relay(
    rec: &Recorder,
    d: &Deployment,
    resp: reqwest::Response,
    started: Instant,
) -> Result<Response, Failure> {
    let content_type = resp.headers().get(header::CONTENT_TYPE).cloned();
    let ct = content_type
        .as_ref()
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    // Owned, so a stream can record once it ends
    let logs = rec.logs();
    let (rec, model, provider) = (rec.clone(), d.model.clone(), d.provider.clone());
    let (in_cost, out_cost) = (d.input_cost_per_mtok, d.output_cost_per_mtok);
    let record = move |(p, c): (u64, u64), streaming, output: Value| {
        rec.record(
            &model,
            &model,
            &provider,
            "success",
            200,
            p,
            c,
            in_cost,
            out_cost,
            elapsed_ms(started),
            streaming,
            Ok(output),
        )
    };
    if ct.starts_with("application/json") {
        let mut body: Value = resp.json().await.map_err(Failure::network)?;
        if body.get("model").is_some() {
            body["model"] = json!(d.model);
        }
        let output = if logs { body.clone() } else { Value::Null };
        record(spend::tokens(&body["usage"]), false, output);
        return Ok(Json(body).into_response());
    }
    // Audio and the like are logged by type only
    let kind = json!(format!("[{ct}]"));

    let aws_stream = ct.starts_with("application/vnd.amazon.eventstream");
    let streaming = aws_stream || ct.starts_with("text/event-stream");
    let content_type = match aws_stream {
        true => Some(HeaderValue::from_static("text/event-stream")),
        false => content_type,
    };
    let usage = Arc::new(Mutex::new((0u64, 0u64)));
    let seen = usage.clone();
    let text = Arc::new(Mutex::new(String::new()));
    let heard = text.clone();
    let bytes = match aws_stream {
        true => bedrock::to_sse(Box::pin(resp.bytes_stream())).boxed(),
        false => resp.bytes_stream().boxed(),
    };
    let body = if streaming {
        // Running totals: Anthropic's message_start then message_delta, the Responses API's
        // response.completed, OpenAI's usage chunk
        sse::tap(bytes, move |data| {
            let Ok(v) = serde_json::from_str::<Value>(data) else {
                return;
            };
            let mut total = seen.lock().unwrap_or_else(|e| e.into_inner());
            for u in [&v["usage"], &v["message"]["usage"], &v["response"]["usage"]] {
                let (p, c) = spend::tokens(u);
                *total = (total.0.max(p), total.1.max(c));
            }
            if logs && let Some(t) = export::stream_text(&v) {
                heard.lock().unwrap_or_else(|e| e.into_inner()).push_str(t);
            }
        })
        .boxed()
    } else {
        bytes.boxed()
    };
    let body = body.chain(stream::once(async move {
        let output = match (logs, streaming) {
            (false, _) => Value::Null,
            (true, true) => export::assistant(&text.lock().unwrap_or_else(|e| e.into_inner())),
            (true, false) => kind,
        };
        record(
            *usage.lock().unwrap_or_else(|e| e.into_inner()),
            streaming,
            output,
        );
        Ok(Bytes::new())
    }));
    let mut out = Response::builder();
    if let Some(ct) = content_type {
        out = out.header(header::CONTENT_TYPE, ct);
    }
    let out = out
        .body(Body::from_stream(body))
        .expect("headers came from a valid response");
    Ok(answered_by(out, d))
}

/// One model's connection test
#[derive(serde::Serialize, utoipa::ToSchema)]
pub struct ModelCheck {
    /// The provider's name for the model
    pub model: String,
    pub latency_ms: u64,
    /// What went wrong, as the provider said it; null = it answered
    pub error: Option<String>,
}

/// Says which model and provider answered: after a fallback, not the ones asked for
fn answered_by(mut r: Response, d: &Deployment) -> Response {
    for (k, v) in [("x-ullm-model", &d.model), ("x-ullm-provider", &d.provider)] {
        if let Ok(v) = HeaderValue::from_bytes(v.as_bytes()) {
            r.headers_mut().insert(k, v);
        }
    }
    r
}

/// Adds the cost in USD to a reply's OpenAI `usage`, when the deployment has prices
fn add_cost(reply: &mut Value, in_cost: Option<f64>, out_cost: Option<f64>) -> bool {
    let Some(u) = reply.get_mut("usage").and_then(Value::as_object_mut) else {
        return false;
    };
    if in_cost.is_none() && out_cost.is_none() {
        return false;
    }
    let n = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
    let cost = spend::cost(
        in_cost,
        out_cost,
        n("prompt_tokens"),
        n("completion_tokens"),
    );
    u.insert("cost".into(), json!(cost));
    true
}

/// Builds the caller's response and records the request's cost. `d.model` is the model that
/// actually answered, which differs from the requested one after a fallback.
fn respond(
    rec: &Recorder,
    d: &Deployment,
    upstream: Upstream,
    started: Instant,
    client_wants_usage: bool,
) -> Response {
    match upstream {
        Upstream::Json(mut body) => {
            body["model"] = json!(d.model);
            let u = &body["usage"];
            let prompt = u["prompt_tokens"].as_u64().unwrap_or(0);
            let completion = u["completion_tokens"].as_u64().unwrap_or(0);
            let output = match rec.logs() {
                true => body["choices"][0]["message"].clone(),
                false => Value::Null,
            };
            rec.record(
                &d.model,
                &d.model,
                &d.provider,
                "success",
                200,
                prompt,
                completion,
                d.input_cost_per_mtok,
                d.output_cost_per_mtok,
                elapsed_ms(started),
                false,
                Ok(output),
            );
            add_cost(&mut body, d.input_cost_per_mtok, d.output_cost_per_mtok);
            answered_by(Json(body).into_response(), d)
        }
        Upstream::Stream(resp) => {
            let bytes = Box::pin(resp.bytes_stream());
            let rec = rec.clone();
            let model = d.model.clone();
            let provider = d.provider.clone();
            let in_cost = d.input_cost_per_mtok;
            let out_cost = d.output_cost_per_mtok;
            // The reply's text, put together for logging integrations
            let text = rec.logs().then(|| Arc::new(Mutex::new(String::new())));
            let heard = text.clone();
            let output = move || match &text {
                Some(t) => export::assistant(&t.lock().unwrap_or_else(|e| e.into_inner())),
                None => Value::Null,
            };

            let body = match providers::speaks_anthropic(d) {
                false => {
                    // Usage arrives in a final chunk (we forced stream_options.include_usage on).
                    // Capture it for cost, and hide that chunk unless the caller asked for it.
                    let usage = Arc::new(Mutex::new((0u64, 0u64)));
                    let cap = usage.clone();
                    let out = sse::events(bytes)
                        .filter_map(move |ev| {
                            let cap = cap.clone();
                            let heard = heard.clone();
                            async move {
                                let data = match ev {
                                    Ok(d) => d,
                                    Err(e) => return Some(Err(e)),
                                };
                                if data.trim() == "[DONE]" {
                                    return Some(Ok(Bytes::from_static(b"data: [DONE]\n\n")));
                                }
                                let mut v =
                                    serde_json::from_str::<Value>(data.trim()).unwrap_or_default();
                                if let Some(h) = &heard
                                    && let Some(t) = export::stream_text(&v)
                                {
                                    h.lock().unwrap_or_else(|e| e.into_inner()).push_str(t);
                                }
                                if !v["usage"].is_null() {
                                    let p = v["usage"]["prompt_tokens"].as_u64().unwrap_or(0);
                                    let c = v["usage"]["completion_tokens"].as_u64().unwrap_or(0);
                                    *cap.lock().unwrap_or_else(|e| e.into_inner()) = (p, c);
                                    let has_choices =
                                        v["choices"].as_array().is_some_and(|a| !a.is_empty());
                                    if !has_choices && !client_wants_usage {
                                        return None; // usage-only chunk the caller didn't request
                                    }
                                    if add_cost(&mut v, in_cost, out_cost) {
                                        return Some(Ok(Bytes::from(format!("data: {v}\n\n"))));
                                    }
                                }
                                Some(Ok(Bytes::from(format!("data: {data}\n\n"))))
                            }
                        })
                        .chain(stream::once(async move {
                            let (p, c) = *usage.lock().unwrap_or_else(|e| e.into_inner());
                            rec.record(
                                &model,
                                &model,
                                &provider,
                                "success",
                                200,
                                p,
                                c,
                                in_cost,
                                out_cost,
                                elapsed_ms(started),
                                true,
                                Ok(output()),
                            );
                            Ok::<Bytes, reqwest::Error>(Bytes::new())
                        }));
                    Body::from_stream(out)
                }
                true => {
                    // Claude on Bedrock streams in AWS's binary format, the rest in SSE
                    let events = if d.kind == ProviderKind::Bedrock {
                        bedrock::events(bytes).boxed()
                    } else {
                        sse::events(bytes).boxed()
                    };
                    let conv = Arc::new(Mutex::new(anthropic::StreamConverter::new(
                        &model,
                        client_wants_usage,
                    )));
                    let conv_end = conv.clone();
                    let chunks = events
                        .flat_map(move |ev| {
                            if let (Some(h), Ok(ev)) = (&heard, &ev)
                                && let Ok(v) = serde_json::from_str::<Value>(ev)
                                && let Some(t) = export::stream_text(&v)
                            {
                                h.lock().unwrap_or_else(|e| e.into_inner()).push_str(t);
                            }
                            let out: Vec<Result<Bytes, reqwest::Error>> = match ev {
                                Ok(ev) => conv
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .convert(&ev)
                                    .into_iter()
                                    .map(|mut c| {
                                        add_cost(&mut c, in_cost, out_cost);
                                        Ok(Bytes::from(format!("data: {c}\n\n")))
                                    })
                                    .collect(),
                                Err(e) => vec![Err(e)],
                            };
                            stream::iter(out)
                        })
                        .chain(stream::once(async move {
                            let (p, c) = conv_end
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .usage_tokens();
                            rec.record(
                                &model,
                                &model,
                                &provider,
                                "success",
                                200,
                                p,
                                c,
                                in_cost,
                                out_cost,
                                elapsed_ms(started),
                                true,
                                Ok(output()),
                            );
                            Ok::<_, reqwest::Error>(Bytes::from_static(b"data: [DONE]\n\n"))
                        }));
                    Body::from_stream(chunks)
                }
            };
            let r = Response::builder()
                .header(header::CONTENT_TYPE, "text/event-stream")
                .header(header::CACHE_CONTROL, "no-cache")
                .body(body)
                .expect("static headers are valid");
            answered_by(r, d)
        }
    }
}

#[cfg(test)]
mod relay_tests {
    use axum::{Router, routing::post};

    use super::*;

    pub(super) const SSE: &str = "event: message_start\n\
        data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":10,\"cache_read_input_tokens\":5,\"output_tokens\":1}}}\n\n\
        event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"text\":\"hi\"}}\n\n\
        event: message_delta\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":7}}\n\n";

    pub(super) fn deployment(url: &str, model: &str) -> Deployment {
        Deployment {
            deployment_id: 1,
            model: model.into(),
            provider: "p".into(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: url.into(),
            api_key: None,
            upstream_model: "upstream-name".into(),
            weight: 1,
            input_cost_per_mtok: None,
            output_cost_per_mtok: None,
        }
    }

    /// The tokens recorded in Prometheus for `model`
    fn tokens(gw: &Gateway, model: &str, kind: &str) -> String {
        let label = |k: &str, v: &str| format!("{k}=\"{v}\"");
        gw.metrics
            .render()
            .lines()
            .find(|l| {
                l.starts_with("ullm_tokens_total{")
                    && l.contains(&label("model", model))
                    && l.contains(&label("kind", kind))
            })
            .and_then(|l| l.rsplit(' ').next())
            .unwrap_or("none")
            .to_string()
    }

    #[tokio::test]
    async fn relays_replies_and_records_their_tokens() {
        let app = Router::new()
            .route("/sse", post(|| async { ([(header::CONTENT_TYPE, "text/event-stream")], SSE) }))
            .route("/json", post(|| async {
                Json(json!({ "model": "upstream-name", "usage": { "input_tokens": 3, "output_tokens": 4 } }))
            }))
            .route("/audio", post(|| async { ([(header::CONTENT_TYPE, "audio/mpeg")], vec![1u8, 2, 3]) }))
            .route("/aws", post(|| async {
                use crate::providers::bedrock::tests::{chunk, frame};
                let events = [
                    json!({ "type": "message_start", "message": { "id": "msg_1",
                            "usage": { "input_tokens": 10, "cache_read_input_tokens": 5, "output_tokens": 1 } } }),
                    json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "hi" } }),
                    json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn" }, "usage": { "output_tokens": 7 } }),
                    json!({ "type": "message_stop" }),
                ];
                let body: Vec<u8> = events.iter().flat_map(|e| frame(&chunk(e))).collect();
                ([(header::CONTENT_TYPE, "application/vnd.amazon.eventstream")], body)
            }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        // Never connects: recording's DB writes fail in the background and are only logged
        let db = sqlx::postgres::PgPoolOptions::new()
            .acquire_timeout(Duration::from_millis(100))
            .connect_lazy("postgres://localhost:1/none")
            .unwrap();
        let secrets = Arc::new(SecretBox::from_hex(&"00".repeat(32)).unwrap());
        let gw = Gateway::new(db, secrets, Arc::default(), Arc::new(Metrics::new()), None);
        let rec = Recorder::new(&gw, &KeyContext::master());
        let relay_from = |path: &'static str, model: &'static str| {
            let (url, rec) = (url.clone(), rec.clone());
            async move {
                let d = deployment(&url, model);
                let resp = Client::new()
                    .post(format!("{url}{path}"))
                    .send()
                    .await
                    .unwrap();
                let out = relay(&rec, &d, resp, Instant::now()).await.ok().unwrap();
                let ct = out.headers()[header::CONTENT_TYPE]
                    .to_str()
                    .unwrap()
                    .to_string();
                (
                    ct,
                    axum::body::to_bytes(out.into_body(), usize::MAX)
                        .await
                        .unwrap(),
                )
            }
        };

        // A stream goes through byte for byte (event names included); its tokens still count
        let (ct, body) = relay_from("/sse", "m-stream").await;
        assert_eq!(
            (ct.as_str(), &body[..]),
            ("text/event-stream", SSE.as_bytes())
        );
        assert_eq!(
            tokens(&gw, "m-stream", "prompt"),
            "15",
            "input plus cached input"
        );
        assert_eq!(tokens(&gw, "m-stream", "completion"), "7");

        // JSON shows our model name
        let (_, body) = relay_from("/json", "m-json").await;
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["model"], "m-json");
        assert_eq!(tokens(&gw, "m-json", "completion"), "4");

        // Anything else is passed on as it is
        let (ct, body) = relay_from("/audio", "m-audio").await;
        assert_eq!((ct.as_str(), &body[..]), ("audio/mpeg", &[1u8, 2, 3][..]));

        // Bedrock's binary stream reaches Anthropic callers as SSE, tokens counted
        let (ct, body) = relay_from("/aws", "m-aws").await;
        assert_eq!(ct, "text/event-stream");
        let body = String::from_utf8(body.to_vec()).unwrap();
        assert!(body.starts_with("event: message_start\ndata: {"), "{body}");
        assert!(body.contains("event: message_delta\n"));
        assert_eq!(tokens(&gw, "m-aws", "prompt"), "15");
        assert_eq!(tokens(&gw, "m-aws", "completion"), "7");

        // and OpenAI callers (chat) as OpenAI chunks
        let d = Deployment {
            kind: ProviderKind::Bedrock,
            upstream_model: "us.anthropic.claude-x-v1:0".into(),
            ..deployment(&url, "m-chat")
        };
        let resp = Client::new()
            .post(format!("{url}/aws"))
            .send()
            .await
            .unwrap();
        let out = respond(&rec, &d, Upstream::Stream(resp), Instant::now(), false);
        let body = axum::body::to_bytes(out.into_body(), usize::MAX)
            .await
            .unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();
        assert!(
            body.contains("\"chat.completion.chunk\"") && body.contains("\"content\":\"hi\""),
            "{body}"
        );
        assert!(body.ends_with("data: [DONE]\n\n"));
        assert_eq!(tokens(&gw, "m-chat", "prompt"), "15");
    }
}

#[cfg(test)]
mod reply_info_tests {
    use axum::{Router, routing::post};

    use super::*;
    use crate::providers::bedrock::tests::{chunk, frame};

    const CHAT_SSE: &str = "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n\
        data: {\"choices\":[],\"usage\":{\"prompt_tokens\":1000,\"completion_tokens\":100}}\n\n\
        data: [DONE]\n\n";

    /// The streamed chunk that carries `usage`
    async fn usage_chunk(r: Response) -> Value {
        let body = axum::body::to_bytes(r.into_body(), usize::MAX)
            .await
            .unwrap();
        String::from_utf8(body.to_vec())
            .unwrap()
            .split("\n\n")
            .filter_map(|e| e.strip_prefix("data: "))
            .filter_map(|d| serde_json::from_str::<Value>(d).ok())
            .find(|v| !v["usage"].is_null())
            .expect("no usage chunk")
    }

    #[tokio::test]
    async fn replies_say_who_answered_and_what_it_cost() {
        let app = Router::new()
            .route("/chat-sse", post(|| async { ([(header::CONTENT_TYPE, "text/event-stream")], CHAT_SSE) }))
            .route("/aws", post(|| async {
                let events = [
                    json!({ "type": "message_start", "message": { "usage": { "input_tokens": 1000, "output_tokens": 1 } } }),
                    json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "hi" } }),
                    json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn" }, "usage": { "output_tokens": 100 } }),
                    json!({ "type": "message_stop" }),
                ];
                let body: Vec<u8> = events.iter().flat_map(|e| frame(&chunk(e))).collect();
                ([(header::CONTENT_TYPE, "application/vnd.amazon.eventstream")], body)
            }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let db = sqlx::postgres::PgPoolOptions::new()
            .acquire_timeout(Duration::from_millis(100))
            .connect_lazy("postgres://localhost:1/none")
            .unwrap();
        let secrets = Arc::new(SecretBox::from_hex(&"00".repeat(32)).unwrap());
        let gw = Gateway::new(db, secrets, Arc::default(), Arc::new(Metrics::new()), None);
        let rec = Recorder::new(&gw, &KeyContext::master());
        // $2 / $10 per million tokens: 1000 in + 100 out = $0.003
        let priced = |d: Deployment| Deployment {
            provider: "azure-east".into(),
            input_cost_per_mtok: Some(2.0),
            output_cost_per_mtok: Some(10.0),
            ..d
        };
        let call = |path: &str| Client::new().post(format!("{url}{path}")).send();

        // JSON: who answered in headers, the cost in `usage`
        let reply = json!({ "choices": [{ "message": { "role": "assistant", "content": "hi" } }],
                            "usage": { "prompt_tokens": 1000, "completion_tokens": 100 } });
        let r = respond(
            &rec,
            &priced(relay_tests::deployment(&url, "m")),
            Upstream::Json(reply.clone()),
            Instant::now(),
            false,
        );
        assert_eq!(
            (
                &r.headers()["x-ullm-model"],
                &r.headers()["x-ullm-provider"]
            ),
            (&"m".parse().unwrap(), &"azure-east".parse().unwrap())
        );
        let body: Value = serde_json::from_slice(
            &axum::body::to_bytes(r.into_body(), usize::MAX)
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(body["usage"]["cost"], 0.003);
        // No prices set: no cost, rather than a misleading $0
        let r = respond(
            &rec,
            &relay_tests::deployment(&url, "m"),
            Upstream::Json(reply),
            Instant::now(),
            false,
        );
        let body: Value = serde_json::from_slice(
            &axum::body::to_bytes(r.into_body(), usize::MAX)
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(body["usage"].get("cost"), None);

        // Streams: in the usage chunk, for callers who ask for it
        let upstream = Upstream::Stream(call("/chat-sse").await.unwrap());
        let r = respond(
            &rec,
            &priced(relay_tests::deployment(&url, "m")),
            upstream,
            Instant::now(),
            true,
        );
        assert_eq!(r.headers()["x-ullm-provider"], "azure-east");
        assert_eq!(usage_chunk(r).await["usage"]["cost"], 0.003);
        // Claude on Bedrock, turned into OpenAI chunks
        let claude = priced(Deployment {
            kind: ProviderKind::Bedrock,
            upstream_model: "us.anthropic.claude-x-v1:0".into(),
            ..relay_tests::deployment(&url, "m-claude")
        });
        let r = respond(
            &rec,
            &claude,
            Upstream::Stream(call("/aws").await.unwrap()),
            Instant::now(),
            true,
        );
        let usage = usage_chunk(r).await["usage"].clone();
        assert_eq!(
            (
                usage["prompt_tokens"].as_u64(),
                usage["completion_tokens"].as_u64()
            ),
            (Some(1000), Some(100))
        );
        assert_eq!(usage["cost"], 0.003);
    }
}

#[cfg(test)]
mod logging_tests {
    use axum::{Router, routing::post};

    use super::*;
    use crate::providers::bedrock::tests::{chunk, frame};

    const CHAT_SSE: &str = "data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\n\
        data: {\"choices\":[{\"delta\":{\"content\":\"lo\"}}]}\n\n\
        data: {\"choices\":[],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":2}}\n\n\
        data: [DONE]\n\n";

    #[tokio::test]
    async fn logs_each_request_with_its_prompt_and_reply() {
        let app = Router::new()
            .route("/sse", post(|| async { ([(header::CONTENT_TYPE, "text/event-stream")], relay_tests::SSE) }))
            .route("/chat-sse", post(|| async { ([(header::CONTENT_TYPE, "text/event-stream")], CHAT_SSE) }))
            .route("/json", post(|| async {
                Json(json!({ "content": [{ "type": "text", "text": "hey" }], "usage": { "input_tokens": 3, "output_tokens": 4 } }))
            }))
            .route("/aws", post(|| async {
                let events = [
                    json!({ "type": "message_start", "message": { "usage": { "input_tokens": 10, "output_tokens": 1 } } }),
                    json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "hi" } }),
                    json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn" }, "usage": { "output_tokens": 7 } }),
                    json!({ "type": "message_stop" }),
                ];
                let body: Vec<u8> = events.iter().flat_map(|e| frame(&chunk(e))).collect();
                ([(header::CONTENT_TYPE, "application/vnd.amazon.eventstream")], body)
            }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let db = sqlx::postgres::PgPoolOptions::new()
            .acquire_timeout(Duration::from_millis(100))
            .connect_lazy("postgres://localhost:1/none")
            .unwrap();
        let secrets = Arc::new(SecretBox::from_hex(&"00".repeat(32)).unwrap());
        let mut gw = Gateway::new(db, secrets, Arc::default(), Arc::new(Metrics::new()), None);
        // Kept for the Logs page even with no integrations set up
        let kept = Recorder::new(&gw, &KeyContext::master()).with_input("x", || json!("hi"));
        assert_eq!(kept.input.as_deref(), Some(&("x".to_string(), json!("hi"))));

        let (export, mut logged) = Exporter::channel();
        gw.export = Some(Arc::new(export));
        let ask = json!({ "model": "m", "messages": [{ "role": "user", "content": "hi there" }] });
        let rec = Recorder::new(&gw, &KeyContext::master()).with_input("messages", || ask.clone());
        let call = |path: &str| Client::new().post(format!("{url}{path}")).send();
        let drain = |r: Response| axum::body::to_bytes(r.into_body(), usize::MAX);
        let mut next = async || {
            let wait = tokio::time::timeout(Duration::from_secs(5), logged.recv());
            wait.await.expect("nothing was logged").unwrap()
        };

        // A stream passed through: its text put together, with the request and tokens
        let out = relay(
            &rec,
            &relay_tests::deployment(&url, "m-sse"),
            call("/sse").await.unwrap(),
            Instant::now(),
        )
        .await;
        drain(out.ok().unwrap()).await.unwrap();
        let e = next().await;
        assert_eq!(
            (e.api.as_str(), e.model.as_str(), e.status.as_str()),
            ("messages", "m-sse", "success")
        );
        assert_eq!(e.input["messages"][0]["content"], "hi there");
        assert_eq!(e.output, json!({ "role": "assistant", "content": "hi" }));
        assert_eq!(
            (e.prompt_tokens, e.completion_tokens, e.streaming),
            (15, 7, true)
        );
        assert_eq!((e.id.len(), e.span.len()), (32, 16));

        // JSON passed through: the reply as it is
        let out = relay(
            &rec,
            &relay_tests::deployment(&url, "m-json"),
            call("/json").await.unwrap(),
            Instant::now(),
        )
        .await;
        drain(out.ok().unwrap()).await.unwrap();
        assert_eq!(next().await.output["content"][0]["text"], "hey");

        // Chat, streamed from an OpenAI-compatible provider and from Claude on Bedrock
        let out = respond(
            &rec,
            &relay_tests::deployment(&url, "m-chat"),
            Upstream::Stream(call("/chat-sse").await.unwrap()),
            Instant::now(),
            false,
        );
        drain(out).await.unwrap();
        assert_eq!(next().await.output["content"], "Hello");
        let claude = Deployment {
            kind: ProviderKind::Bedrock,
            upstream_model: "us.anthropic.claude-x-v1:0".into(),
            ..relay_tests::deployment(&url, "m-claude")
        };
        let out = respond(
            &rec,
            &claude,
            Upstream::Stream(call("/aws").await.unwrap()),
            Instant::now(),
            false,
        );
        drain(out).await.unwrap();
        assert_eq!(next().await.output["content"], "hi");

        // Chat JSON: the message
        let reply = json!({ "choices": [{ "message": { "role": "assistant", "content": "yo" } }] });
        respond(
            &rec,
            &relay_tests::deployment(&url, "m-chat"),
            Upstream::Json(reply),
            Instant::now(),
            false,
        );
        assert_eq!(
            next().await.output,
            json!({ "role": "assistant", "content": "yo" })
        );

        // A failure: what went wrong
        rec.fail("m", "m", "-", StatusCode::BAD_GATEWAY, 5, "upstream broke");
        let e = next().await;
        assert_eq!(
            (e.status.as_str(), e.error.as_deref()),
            ("error_502", Some("upstream broke"))
        );
        assert_eq!(e.output, Value::Null);

        // A request a guardrail blocked: why, but not what it said
        let card = json!({ "model": "m", "messages": [{ "role": "user", "content": "4111 1111 1111 1111" }] });
        gw.refused(
            &KeyContext::master(),
            &card,
            &LlmError::guardrail("pii", "the request contains a card number"),
        );
        let e = next().await;
        assert_eq!(
            (e.api.as_str(), e.input.clone()),
            ("guardrails", Value::Null)
        );
        assert!(e.error.unwrap().contains("card number"));

        // `LOG_MESSAGES=false`: neither is kept, and the request isn't even copied
        gw.log_messages = false;
        let rec =
            Recorder::new(&gw, &KeyContext::master()).with_input("messages", || unreachable!());
        rec.record(
            "m",
            "m",
            "p",
            "success",
            200,
            1,
            1,
            None,
            None,
            5,
            false,
            Ok(json!("secret reply")),
        );
        let e = next().await;
        assert_eq!(
            (e.api.as_str(), e.input, e.output),
            ("messages", Value::Null, Value::Null)
        );
    }
}

#[cfg(test)]
mod cache_tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn header(r: &Response) -> &str {
        r.headers()[cache::HEADER].to_str().unwrap()
    }

    async fn body(r: Response) -> Bytes {
        axum::body::to_bytes(r.into_body(), usize::MAX)
            .await
            .unwrap()
    }

    /// The real `cached` path against Redis, with a fake provider that counts its calls.
    /// Runs only when `REDIS_URL` is set (e.g. `REDIS_URL=redis://localhost:6379 cargo test`).
    #[tokio::test]
    async fn identical_request_is_served_from_cache() {
        let Some(redis) = crate::limits::redis_from_env().await else {
            return;
        };
        // Never connects: this test's DB calls fail fast and just log errors
        let db = sqlx::postgres::PgPoolOptions::new()
            .acquire_timeout(Duration::from_millis(100))
            .connect_lazy("postgres://localhost:1/none")
            .unwrap();
        let secrets = Arc::new(SecretBox::from_hex(&"00".repeat(32)).unwrap());
        let mut gw = Gateway::new(db, secrets, Arc::default(), Arc::new(Metrics::new()), None);
        gw.cache = Cache::new(Some(redis), 60);
        let key = KeyContext::master();

        let calls = AtomicUsize::new(0);
        let provider = |_req: Value| async {
            let n = calls.fetch_add(1, Ordering::SeqCst);
            Ok(Json(json!({ "id": format!("answer-{n}"), "model": "m" })).into_response())
        };
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let req = json!({ "model": "m", "messages": [{ "role": "user", "content": format!("hi {nanos}") }] });
        let send = |mut req: Value| {
            let ctl = gw.cache.control(&mut req).expect("cache is on");
            gw.cached("chat", req, &key, ctl, provider)
        };

        let first = send(req.clone()).await.unwrap();
        assert_eq!(header(&first), "miss");
        let first = body(first).await;

        // The store is fire-and-forget: wait for it in Redis itself (another request that
        // missed would call the provider again and overwrite the entry)
        let cache_key = cache::key("chat", &req);
        for _ in 0..50 {
            if gw.cache.get(&cache_key).await.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let second = send(req.clone()).await.unwrap();
        assert_eq!(header(&second), "hit");
        assert_eq!(body(second).await, first, "same body as the first answer");
        let calls_before = calls.load(Ordering::SeqCst);

        // Field order, `stream: false` and `user` don't change the key
        let reordered =
            json!({ "user": "u-1", "stream": false, "messages": req["messages"], "model": "m" });
        assert_eq!(header(&send(reordered).await.unwrap()), "hit");

        // `no-cache` skips the lookup and calls the provider
        let mut fresh = req.clone();
        fresh["cache"] = json!({ "no-cache": true });
        assert_eq!(header(&send(fresh).await.unwrap()), "miss");
        assert_eq!(calls.load(Ordering::SeqCst), calls_before + 1);

        // A key out of budget for the model gets no hit: the call path (which rejects it in
        // real use) runs instead
        let broke = KeyContext::out_of_budget_for("m");
        let mut again = req.clone();
        let ctl = gw.cache.control(&mut again).unwrap();
        let resp = gw
            .cached("chat", again, &broke, ctl, provider)
            .await
            .unwrap();
        assert!(
            resp.headers().get(cache::HEADER).is_none(),
            "bypassed the cache"
        );
        assert_eq!(calls.load(Ordering::SeqCst), calls_before + 2);
    }
}
