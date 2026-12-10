//! Prometheus metrics for the gateway, exposed at `GET /metrics` for a Prometheus server
//! to scrape (Grafana, alerting, …). Labels are kept low-cardinality (model, provider,
//! status) on purpose: per-key / per-user history lives in the `request_events` table, which
//! the dashboard queries — high-cardinality labels would blow Prometheus up.

use prometheus::{CounterVec, Encoder, HistogramVec, IntCounterVec, Opts, Registry, TextEncoder};

/// Content type Prometheus expects when scraping `/metrics`.
pub const CONTENT_TYPE: &str = "text/plain; version=0.0.4";

pub struct Metrics {
    registry: Registry,
    requests: IntCounterVec,
    duration: HistogramVec,
    tokens: IntCounterVec,
    cost: CounterVec,
}

impl Metrics {
    pub fn new() -> Self {
        let registry = Registry::new();
        let requests = IntCounterVec::new(
            Opts::new("ullm_requests_total", "Chat completion requests"),
            &["model", "provider", "status"],
        )
        .expect("valid metric");
        let duration = HistogramVec::new(
            prometheus::HistogramOpts::new(
                "ullm_request_duration_seconds",
                "Chat completion latency",
            )
            .buckets(vec![0.05, 0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0]),
            &["model", "provider"],
        )
        .expect("valid metric");
        let tokens = IntCounterVec::new(
            Opts::new("ullm_tokens_total", "Tokens processed"),
            &["model", "provider", "kind"],
        )
        .expect("valid metric");
        let cost = CounterVec::new(
            Opts::new("ullm_cost_usd_total", "Estimated spend in USD"),
            &["model", "provider"],
        )
        .expect("valid metric");

        for c in [&requests, &tokens] {
            registry.register(Box::new(c.clone())).expect("register");
        }
        registry
            .register(Box::new(duration.clone()))
            .expect("register");
        registry.register(Box::new(cost.clone())).expect("register");

        Self {
            registry,
            requests,
            duration,
            tokens,
            cost,
        }
    }

    /// Record one finished request. `status` is "success" or e.g. "error_502".
    #[allow(clippy::too_many_arguments)]
    pub fn observe(
        &self,
        model: &str,
        provider: &str,
        status: &str,
        prompt_tokens: u64,
        completion_tokens: u64,
        cost_usd: f64,
        latency_secs: f64,
    ) {
        self.requests
            .with_label_values(&[model, provider, status])
            .inc();
        self.duration
            .with_label_values(&[model, provider])
            .observe(latency_secs);
        if prompt_tokens > 0 {
            self.tokens
                .with_label_values(&[model, provider, "prompt"])
                .inc_by(prompt_tokens);
        }
        if completion_tokens > 0 {
            self.tokens
                .with_label_values(&[model, provider, "completion"])
                .inc_by(completion_tokens);
        }
        if cost_usd > 0.0 {
            self.cost
                .with_label_values(&[model, provider])
                .inc_by(cost_usd);
        }
    }

    /// The `/metrics` body in Prometheus text format.
    pub fn render(&self) -> String {
        let mut buf = Vec::new();
        if let Err(e) = TextEncoder::new().encode(&self.registry.gather(), &mut buf) {
            tracing::error!("encoding metrics failed: {e}");
        }
        String::from_utf8(buf).unwrap_or_default()
    }
}

impl Default for Metrics {
    fn default() -> Self {
        Self::new()
    }
}
