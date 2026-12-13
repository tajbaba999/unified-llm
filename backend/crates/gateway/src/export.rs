//! Logging integrations, as in LiteLLM: each finished request goes to Langfuse, Datadog and/or
//! an OpenTelemetry collector, in the background and in batches. Set up with environment
//! variables (see `backend/.env.example`); none set = off.

use chrono::{DateTime, Utc};
use reqwest::Client;
use serde_json::{Value, json};
use tokio::sync::mpsc;

/// One finished request
pub(crate) struct Entry {
    /// 32 hex characters (the trace), and 16 more (its one span or generation)
    pub id: String,
    pub span: String,
    /// The API, e.g. `chat/completions` or `messages`
    pub api: String,
    pub model: String,
    pub provider: String,
    pub status: String,
    pub status_code: i32,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub cost_usd: f64,
    pub latency_ms: u64,
    pub streaming: bool,
    pub key_id: Option<i64>,
    pub user_id: Option<i32>,
    pub team_id: Option<i64>,
    pub end_user: Option<String>,
    pub tags: Vec<String>,
    /// The request as sent and the reply; `null` with `LOG_MESSAGES=false`
    pub input: Value,
    pub output: Value,
    pub error: Option<String>,
    pub end: DateTime<Utc>,
}

pub(crate) struct Exporter {
    tx: mpsc::Sender<Entry>,
    messages: bool,
}

#[derive(Debug, PartialEq)]
enum Destination {
    Langfuse {
        host: String,
        public_key: String,
        secret_key: String,
    },
    Datadog {
        url: String,
        api_key: String,
    },
    Otlp {
        url: String,
        headers: Vec<(String, String)>,
        service: String,
    },
}

/// From `LANGFUSE_PUBLIC_KEY` + `LANGFUSE_SECRET_KEY` (+ `LANGFUSE_HOST`), `DD_API_KEY`
/// (+ `DD_SITE`) and `OTEL_EXPORTER_OTLP_ENDPOINT` (+ `OTEL_EXPORTER_OTLP_HEADERS`,
/// `OTEL_SERVICE_NAME`): the names their own SDKs use
fn destinations(env: impl Fn(&str) -> Option<String>) -> Vec<Destination> {
    let mut to = vec![];
    if let (Some(public_key), Some(secret_key)) =
        (env("LANGFUSE_PUBLIC_KEY"), env("LANGFUSE_SECRET_KEY"))
    {
        let host = env("LANGFUSE_HOST").unwrap_or("https://cloud.langfuse.com".into());
        to.push(Destination::Langfuse {
            host: host.trim_end_matches('/').into(),
            public_key,
            secret_key,
        });
    }
    if let Some(api_key) = env("DD_API_KEY") {
        let site = env("DD_SITE").unwrap_or("datadoghq.com".into());
        to.push(Destination::Datadog {
            url: format!("https://http-intake.logs.{site}/api/v2/logs"),
            api_key,
        });
    }
    if let Some(endpoint) = env("OTEL_EXPORTER_OTLP_ENDPOINT") {
        // `key=value` pairs, values percent-encoded (the OpenTelemetry convention)
        let headers = env("OTEL_EXPORTER_OTLP_HEADERS").unwrap_or_default();
        let headers = headers
            .split(',')
            .filter_map(|h| h.split_once('='))
            .map(|(k, v)| (k.trim().to_string(), percent_decode(v.trim())))
            .collect();
        to.push(Destination::Otlp {
            url: format!("{}/v1/traces", endpoint.trim_end_matches('/')),
            headers,
            service: env("OTEL_SERVICE_NAME").unwrap_or("unified-llm".into()),
        });
    }
    to
}

fn percent_decode(s: &str) -> String {
    let mut out = vec![];
    let mut rest = s.as_bytes();
    while let [first, tail @ ..] = rest {
        let hex = tail
            .get(..2)
            .filter(|h| h.iter().all(u8::is_ascii_hexdigit))
            .and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        match (first, hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                rest = &tail[2..];
            }
            _ => {
                out.push(*first);
                rest = tail;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The text in one streamed event: OpenAI chat chunks, Anthropic deltas, Responses API deltas
pub(crate) fn stream_text(v: &Value) -> Option<&str> {
    v["choices"][0]["delta"]["content"]
        .as_str()
        .or_else(|| v["delta"]["text"].as_str())
        .or_else(|| match v["type"] == "response.output_text.delta" {
            true => v["delta"].as_str(),
            false => None,
        })
}

/// A streamed reply, put together
pub(crate) fn assistant(text: &str) -> Value {
    json!({ "role": "assistant", "content": text })
}

/// Requests per batch; Langfuse takes up to 3.5 MB at once
const BATCH: usize = 20;
/// Longest text logged; base64 data (images, audio) is left out entirely
const MAX_TEXT: usize = 32_000;

impl Exporter {
    /// Starts the background sender when any destination is set up
    pub(crate) fn from_env() -> Option<Self> {
        let env = |k: &str| {
            std::env::var(k)
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let to = destinations(env);
        if to.is_empty() {
            return None;
        }
        let names: Vec<&str> = to.iter().map(Destination::name).collect();
        tracing::info!("Sending request logs to {}", names.join(", "));
        let http = Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .expect("Failed to build the HTTP client");
        let (tx, rx) = mpsc::channel(10_000);
        tokio::spawn(worker(rx, http, to));
        let messages = env("LOG_MESSAGES").as_deref() != Some("false");
        Some(Self { tx, messages })
    }

    /// Never waits: when the destinations fall far behind, entries are dropped
    pub(crate) fn send(&self, entry: Entry) {
        if self.tx.try_send(entry).is_err() {
            tracing::warn!("Logging integrations are behind: a request log was dropped");
        }
    }

    /// Prompts and replies as they'll be logged: big base64 data and very long text cut down
    pub(crate) fn prepare(&self, v: Value) -> Value {
        if self.messages {
            shrink(v)
        } else {
            Value::Null
        }
    }

    #[cfg(test)]
    pub(crate) fn channel(messages: bool) -> (Self, mpsc::Receiver<Entry>) {
        let (tx, rx) = mpsc::channel(100);
        (Self { tx, messages }, rx)
    }
}

fn shrink(v: Value) -> Value {
    match v {
        Value::String(s) => Value::String(shrink_text(s)),
        Value::Array(items) => items.into_iter().map(shrink).collect(),
        Value::Object(fields) => fields.into_iter().map(|(k, v)| (k, shrink(v))).collect(),
        v => v,
    }
}

fn shrink_text(s: String) -> String {
    let base64 = |s: &str| {
        s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+/=_-".contains(&b))
    };
    if s.len() > 512 && (s.starts_with("data:") || base64(&s)) {
        return format!("[{} bytes of base64 data]", s.len());
    }
    if s.len() > MAX_TEXT {
        let cut = s.floor_char_boundary(MAX_TEXT);
        return format!("{}… [truncated]", &s[..cut]);
    }
    s
}

/// Sends batches as entries come in: at once when quiet, up to `BATCH` at a time when busy.
/// ponytail: a failed batch is logged, not retried; entries still queued at shutdown are lost
async fn worker(mut rx: mpsc::Receiver<Entry>, http: Client, to: Vec<Destination>) {
    let mut batch = Vec::with_capacity(BATCH);
    while rx.recv_many(&mut batch, BATCH).await > 0 {
        for d in &to {
            if let Err(e) = d.send(&http, &batch).await {
                tracing::warn!("Sending request logs to {} failed: {e}", d.name());
            }
        }
        batch.clear();
    }
}

impl Destination {
    fn name(&self) -> &'static str {
        match self {
            Self::Langfuse { .. } => "Langfuse",
            Self::Datadog { .. } => "Datadog",
            Self::Otlp { .. } => "OpenTelemetry",
        }
    }

    async fn send(&self, http: &Client, batch: &[Entry]) -> Result<(), String> {
        let req = match self {
            // ponytail: Langfuse's batch API; its OTel endpoint is the upgrade if this is retired
            Self::Langfuse {
                host,
                public_key,
                secret_key,
            } => http
                .post(format!("{host}/api/public/ingestion"))
                .basic_auth(public_key, Some(secret_key))
                .json(&langfuse(batch)),
            Self::Datadog { url, api_key } => http
                .post(url)
                .header("DD-API-KEY", api_key)
                .json(&datadog(batch)),
            Self::Otlp {
                url,
                headers,
                service,
            } => headers
                .iter()
                .fold(http.post(url), |r, (k, v)| r.header(k, v))
                .json(&otlp(batch, service)),
        };
        let resp = req.send().await.map_err(|e| e.to_string())?;
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        // Langfuse answers 207 with a list of the events it refused
        let refused = serde_json::from_str::<Value>(&body)
            .is_ok_and(|v| v["errors"].as_array().is_some_and(|e| !e.is_empty()));
        if !status.is_success() || refused {
            let body: String = body.chars().take(500).collect();
            return Err(format!("{status}: {body}"));
        }
        Ok(())
    }
}

impl Entry {
    fn start(&self) -> DateTime<Utc> {
        self.end - chrono::Duration::milliseconds(self.latency_ms as i64)
    }

    fn ok(&self) -> bool {
        self.status == "success"
    }
}

fn event_id() -> String {
    ullm_core::tokens::random_token()[..32].to_string()
}

fn langfuse(batch: &[Entry]) -> Value {
    let events: Vec<Value> = batch
        .iter()
        .flat_map(|e| {
            let start = e.start().to_rfc3339();
            let meta = json!({ "provider": e.provider, "status": e.status,
                "status_code": e.status_code, "streaming": e.streaming, "latency_ms": e.latency_ms,
                "key_id": e.key_id, "user_id": e.user_id, "team_id": e.team_id });
            let mut generation = json!({
                "id": e.span, "traceId": e.id, "name": e.api, "model": e.model,
                "startTime": start, "endTime": e.end.to_rfc3339(),
                "input": e.input, "output": e.output, "metadata": meta,
                "usageDetails": { "input": e.prompt_tokens, "output": e.completion_tokens },
                "level": if e.ok() { "DEFAULT" } else { "ERROR" }, "statusMessage": e.error,
            });
            // Without a price here, Langfuse works one out from the model name
            if e.cost_usd > 0.0 {
                generation["costDetails"] = json!({ "total": e.cost_usd });
            }
            [
                json!({ "id": event_id(), "type": "trace-create", "timestamp": start, "body": {
                    "id": e.id, "timestamp": start, "name": e.api, "userId": e.end_user,
                    "tags": e.tags, "input": e.input, "output": e.output, "metadata": meta } }),
                json!({ "id": event_id(), "type": "generation-create", "timestamp": start,
                        "body": generation }),
            ]
        })
        .collect();
    json!({ "batch": events })
}

fn datadog(batch: &[Entry]) -> Value {
    batch
        .iter()
        .map(|e| {
            json!({
                "ddsource": "unified-llm", "service": "unified-llm",
                "ddtags": format!("model:{},provider:{},api:{}", e.model, e.provider, e.api),
                "date": e.end.to_rfc3339(),
                "status": if e.ok() { "info" } else { "error" },
                "message": format!("{} {} {} in {} ms", e.api, e.model, e.status, e.latency_ms),
                "usr": { "id": e.end_user },
                "llm": {
                    "api": e.api, "model": e.model, "provider": e.provider,
                    "status": e.status, "status_code": e.status_code,
                    "prompt_tokens": e.prompt_tokens, "completion_tokens": e.completion_tokens,
                    "cost_usd": e.cost_usd, "latency_ms": e.latency_ms, "streaming": e.streaming,
                    "key_id": e.key_id, "user_id": e.user_id, "team_id": e.team_id, "tags": e.tags,
                    "input": e.input, "output": e.output, "error": e.error,
                },
            })
        })
        .collect()
}

/// OTLP/HTTP JSON, with OpenTelemetry's GenAI attribute names
fn otlp(batch: &[Entry], service: &str) -> Value {
    let attr = |key: &str, v: Value| {
        let value = match v {
            Value::Null => return None,
            Value::Bool(b) => json!({ "boolValue": b }),
            Value::Number(n) if n.is_f64() => json!({ "doubleValue": n }),
            Value::Number(n) => json!({ "intValue": n.to_string() }),
            Value::String(s) => json!({ "stringValue": s }),
            other => json!({ "stringValue": other.to_string() }),
        };
        Some(json!({ "key": key, "value": value }))
    };
    let nanos = |t: DateTime<Utc>| t.timestamp_nanos_opt().unwrap_or(0).to_string();
    // Prompts and replies as JSON text; tags comma-separated
    let text = |v: &Value| match v {
        Value::Null => Value::Null,
        v => json!(v.to_string()),
    };
    let spans: Vec<Value> = batch
        .iter()
        .map(|e| {
            let tags = match e.tags.is_empty() {
                true => Value::Null,
                false => json!(e.tags.join(",")),
            };
            let attributes: Vec<Value> = [
                attr("gen_ai.operation.name", json!(e.api)),
                attr("gen_ai.provider.name", json!(e.provider)),
                attr("gen_ai.request.model", json!(e.model)),
                attr("gen_ai.usage.input_tokens", json!(e.prompt_tokens)),
                attr("gen_ai.usage.output_tokens", json!(e.completion_tokens)),
                attr("gen_ai.input.messages", text(&e.input)),
                attr("gen_ai.output.messages", text(&e.output)),
                attr("http.response.status_code", json!(e.status_code)),
                attr("enduser.id", json!(e.end_user)),
                attr("ullm.status", json!(e.status)),
                attr("ullm.cost_usd", json!(e.cost_usd)),
                attr("ullm.latency_ms", json!(e.latency_ms)),
                attr("ullm.streaming", json!(e.streaming)),
                attr("ullm.key_id", json!(e.key_id)),
                attr("ullm.user_id", json!(e.user_id)),
                attr("ullm.team_id", json!(e.team_id)),
                attr("ullm.tags", tags),
            ]
            .into_iter()
            .flatten()
            .collect();
            let status = match &e.error {
                None => json!({ "code": 1 }),
                Some(message) => json!({ "code": 2, "message": message }),
            };
            json!({
                "traceId": e.id, "spanId": e.span, "name": format!("{} {}", e.api, e.model),
                "kind": 3, // client
                "startTimeUnixNano": nanos(e.start()), "endTimeUnixNano": nanos(e.end),
                "attributes": attributes, "status": status,
            })
        })
        .collect();
    json!({ "resourceSpans": [{
        "resource": { "attributes": [attr("service.name", json!(service))] },
        "scopeSpans": [{ "scope": { "name": "unified-llm" }, "spans": spans }],
    }] })
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::HashMap;

    use axum::{Router, http::HeaderMap, routing::post};
    use base64::{Engine, engine::general_purpose::STANDARD};
    use serde_json::json;

    use super::*;

    pub(crate) fn entry(status: &str) -> Entry {
        Entry {
            id: "0af7651916cd43dd8448eb211c80319c".into(),
            span: "b7ad6b7169203331".into(),
            api: "chat/completions".into(),
            model: "gpt-4o".into(),
            provider: "openai".into(),
            status: status.into(),
            status_code: if status == "success" { 200 } else { 502 },
            prompt_tokens: 10,
            completion_tokens: 5,
            cost_usd: 0.25,
            latency_ms: 1500,
            streaming: false,
            key_id: Some(7),
            user_id: Some(3),
            team_id: None,
            end_user: Some("cust-42".into()),
            tags: vec!["prod".into()],
            input: json!({ "messages": [{ "role": "user", "content": "hi" }] }),
            output: json!({ "role": "assistant", "content": "hello" }),
            error: (status != "success").then(|| "upstream broke".to_string()),
            end: "2026-12-13T10:00:01.500Z".parse().unwrap(),
        }
    }

    #[test]
    fn reads_destinations_from_the_environment() {
        let env = |vars: &[(&str, &str)]| {
            let vars: HashMap<String, String> = vars
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            destinations(move |k| vars.get(k).cloned())
        };
        assert!(env(&[]).is_empty());
        // Langfuse needs both keys; cloud unless LANGFUSE_HOST says otherwise
        assert!(env(&[("LANGFUSE_PUBLIC_KEY", "pk")]).is_empty());
        assert_eq!(
            env(&[("LANGFUSE_PUBLIC_KEY", "pk"), ("LANGFUSE_SECRET_KEY", "sk")]),
            [Destination::Langfuse {
                host: "https://cloud.langfuse.com".into(),
                public_key: "pk".into(),
                secret_key: "sk".into()
            }]
        );
        let all = env(&[
            ("LANGFUSE_PUBLIC_KEY", "pk"),
            ("LANGFUSE_SECRET_KEY", "sk"),
            ("LANGFUSE_HOST", "http://langfuse:3000/"),
            ("DD_API_KEY", "dd"),
            ("DD_SITE", "datadoghq.eu"),
            ("OTEL_EXPORTER_OTLP_ENDPOINT", "http://collector:4318/"),
            (
                "OTEL_EXPORTER_OTLP_HEADERS",
                "Authorization=Basic%20cGs6c2s=, x-team = t1",
            ),
        ]);
        assert_eq!(
            all,
            [
                Destination::Langfuse {
                    host: "http://langfuse:3000".into(),
                    public_key: "pk".into(),
                    secret_key: "sk".into()
                },
                Destination::Datadog {
                    url: "https://http-intake.logs.datadoghq.eu/api/v2/logs".into(),
                    api_key: "dd".into()
                },
                Destination::Otlp {
                    url: "http://collector:4318/v1/traces".into(),
                    headers: vec![
                        ("Authorization".into(), "Basic cGs6c2s=".into()),
                        ("x-team".into(), "t1".into())
                    ],
                    service: "unified-llm".into()
                },
            ]
        );
    }

    #[test]
    fn cuts_down_what_is_logged() {
        let (on, _rx) = Exporter::channel(true);
        let image = "A".repeat(5_000);
        let long = "word ".repeat(20_000);
        let v = on.prepare(json!({
            "messages": [{ "role": "user", "content": [
                { "type": "text", "text": "what's this?" },
                { "type": "image_url", "image_url": { "url": format!("data:image/png;base64,{image}") } },
            ]}],
            "source": { "data": image },
            "essay": long,
            "n": 1,
        }));
        assert_eq!(v["messages"][0]["content"][0]["text"], "what's this?");
        let url = v["messages"][0]["content"][1]["image_url"]["url"]
            .as_str()
            .unwrap();
        assert!(url.starts_with("[") && url.len() < 100, "{url}");
        assert!(v["source"]["data"].as_str().unwrap().len() < 100);
        let essay = v["essay"].as_str().unwrap();
        assert!(
            essay.len() < 40_000 && essay.ends_with("[truncated]"),
            "{}",
            &essay[essay.len() - 30..]
        );
        assert_eq!(v["n"], 1);

        let (off, _rx) = Exporter::channel(false);
        assert_eq!(off.prepare(json!({ "messages": [] })), Value::Null);
    }

    /// What a fake receiver got: (path, headers, body)
    type Got = (String, HeaderMap, Value);

    async fn receiver() -> (String, mpsc::UnboundedReceiver<Got>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let app = Router::new().fallback(post(
            move |uri: axum::http::Uri, headers: HeaderMap, body: axum::body::Bytes| {
                let tx = tx.clone();
                async move {
                    let body = serde_json::from_slice(&body).unwrap();
                    tx.send((uri.path().to_string(), headers, body)).unwrap();
                    // Langfuse answers 207 with per-event results
                    (
                        axum::http::StatusCode::from_u16(207).unwrap(),
                        "{\"successes\":[],\"errors\":[]}",
                    )
                }
            },
        ));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (url, rx)
    }

    #[tokio::test]
    async fn sends_each_destination_its_format() {
        let (url, mut got) = receiver().await;
        let (tx, rx) = mpsc::channel(10);
        let to = vec![
            Destination::Langfuse {
                host: url.clone(),
                public_key: "pk".into(),
                secret_key: "sk".into(),
            },
            Destination::Datadog {
                url: format!("{url}/api/v2/logs"),
                api_key: "dd".into(),
            },
            Destination::Otlp {
                url: format!("{url}/v1/traces"),
                headers: vec![("x-team".into(), "t1".into())],
                service: "gw".into(),
            },
        ];
        tokio::spawn(worker(rx, Client::new(), to));
        tx.send(entry("success")).await.unwrap();
        tx.send(entry("error_502")).await.unwrap();
        let mut by_path = HashMap::new();
        // Both entries may arrive in one batch or two
        while by_path.values().map(|v: &Vec<Got>| v.len()).sum::<usize>() < 3
            || by_path
                .values()
                .any(|v: &Vec<Got>| v.iter().map(|g| count(&g.0, &g.2)).sum::<usize>() < 2)
        {
            let wait = tokio::time::timeout(std::time::Duration::from_secs(5), got.recv());
            let g = wait.await.expect("nothing arrived").unwrap();
            by_path.entry(g.0.clone()).or_insert_with(Vec::new).push(g);
        }

        // Langfuse: a trace and a generation per request, with usage, cost and errors
        let lf = &by_path["/api/public/ingestion"];
        let auth = lf[0].1["authorization"].to_str().unwrap().to_string();
        assert_eq!(auth, format!("Basic {}", STANDARD.encode("pk:sk")));
        let events: Vec<&Value> = lf
            .iter()
            .flat_map(|g| g.2["batch"].as_array().unwrap())
            .collect();
        let of = |t: &str| events.iter().filter(|e| e["type"] == t).collect::<Vec<_>>();
        let (traces, gens) = (of("trace-create"), of("generation-create"));
        assert_eq!((traces.len(), gens.len()), (2, 2));
        assert_eq!(traces[0]["body"]["id"], "0af7651916cd43dd8448eb211c80319c");
        assert_eq!(traces[0]["body"]["userId"], "cust-42");
        assert_eq!(traces[0]["body"]["tags"], json!(["prod"]));
        let g = &gens[0]["body"];
        assert_eq!(g["traceId"], traces[0]["body"]["id"]);
        assert_eq!(g["model"], "gpt-4o");
        assert_eq!(g["usageDetails"], json!({ "input": 10, "output": 5 }));
        assert_eq!(g["costDetails"], json!({ "total": 0.25 }));
        assert_eq!(g["output"]["content"], "hello");
        assert_eq!(g["startTime"], "2026-12-13T10:00:00+00:00");
        assert_eq!(g["level"], "DEFAULT");
        assert_eq!(
            (
                gens[1]["body"]["level"].as_str(),
                gens[1]["body"]["statusMessage"].as_str()
            ),
            (Some("ERROR"), Some("upstream broke"))
        );
        assert_ne!(
            events[0]["id"], events[1]["id"],
            "each event has its own id"
        );

        // Datadog: one log per request, errors at error level
        let dd = &by_path["/api/v2/logs"];
        assert_eq!(dd[0].1["dd-api-key"], "dd");
        let logs: Vec<&Value> = dd.iter().flat_map(|g| g.2.as_array().unwrap()).collect();
        assert_eq!(logs[0]["status"], "info");
        assert_eq!(logs[1]["status"], "error");
        assert_eq!(logs[0]["service"], "unified-llm");
        assert_eq!(logs[0]["llm"]["cost_usd"], 0.25);
        assert_eq!(logs[0]["llm"]["input"]["messages"][0]["content"], "hi");
        assert_eq!(logs[1]["llm"]["error"], "upstream broke");

        // OpenTelemetry: a GenAI span per request
        let ot = &by_path["/v1/traces"];
        assert_eq!(ot[0].1["x-team"], "t1");
        let rs = &ot[0].2["resourceSpans"][0];
        assert_eq!(
            rs["resource"]["attributes"][0],
            json!({ "key": "service.name", "value": { "stringValue": "gw" } })
        );
        let spans: Vec<&Value> = ot
            .iter()
            .flat_map(|g| {
                g.2["resourceSpans"][0]["scopeSpans"][0]["spans"]
                    .as_array()
                    .unwrap()
            })
            .collect();
        let span = spans[0];
        assert_eq!(
            (span["traceId"].as_str(), span["spanId"].as_str()),
            (
                Some("0af7651916cd43dd8448eb211c80319c"),
                Some("b7ad6b7169203331")
            )
        );
        assert_eq!(span["startTimeUnixNano"], "1797156000000000000");
        assert_eq!(span["status"]["code"], 1);
        assert_eq!(
            spans[1]["status"],
            json!({ "code": 2, "message": "upstream broke" })
        );
        let attr = |k: &str| {
            span["attributes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["key"] == k)
                .map(|a| a["value"].clone())
        };
        assert_eq!(
            attr("gen_ai.request.model"),
            Some(json!({ "stringValue": "gpt-4o" }))
        );
        assert_eq!(
            attr("gen_ai.usage.input_tokens"),
            Some(json!({ "intValue": "10" }))
        );
        assert_eq!(attr("ullm.cost_usd"), Some(json!({ "doubleValue": 0.25 })));
        let input = attr("gen_ai.input.messages").unwrap();
        assert!(input["stringValue"].as_str().unwrap().contains("\"hi\""));
        assert_eq!(attr("ullm.team_id"), None, "unset values are left out");
    }

    /// Requests in one received body
    fn count(path: &str, body: &Value) -> usize {
        match path {
            "/api/public/ingestion" => body["batch"].as_array().map_or(0, |b| b.len() / 2),
            "/api/v2/logs" => body.as_array().map_or(0, Vec::len),
            _ => body["resourceSpans"][0]["scopeSpans"][0]["spans"]
                .as_array()
                .map_or(0, Vec::len),
        }
    }
}
