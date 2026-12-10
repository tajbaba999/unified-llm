//! One row per finished request in `request_events`. This is what the dashboard's analytics
//! read (per-key / per-model / over-time), and doubles as a LiteLLM-style spend log.
//! Written in the background so callers don't wait.

use sqlx::PgPool;

pub struct Event<'a> {
    pub key_id: Option<i64>,
    pub user_id: Option<i32>,
    pub team_id: Option<i64>,
    pub model: &'a str,
    pub provider: &'a str,
    /// "success" or an error label like "error_502"
    pub status: &'a str,
    pub status_code: i32,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub cost_usd: f64,
    pub latency_ms: u64,
    pub streaming: bool,
}

pub fn record(db: PgPool, e: Event<'_>) {
    let model = e.model.to_string();
    let provider = e.provider.to_string();
    let status = e.status.to_string();
    let (key_id, user_id, team_id, status_code, streaming) =
        (e.key_id, e.user_id, e.team_id, e.status_code, e.streaming);
    let prompt = e.prompt_tokens as i64;
    let completion = e.completion_tokens as i64;
    let cost = e.cost_usd;
    let latency = e.latency_ms as i64;

    tokio::spawn(async move {
        let result = sqlx::query(
            "INSERT INTO request_events
                 (key_id, user_id, team_id, model, provider, status, status_code,
                  prompt_tokens, completion_tokens, cost_usd, latency_ms, streaming)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
        )
        .bind(key_id)
        .bind(user_id)
        .bind(team_id)
        .bind(model)
        .bind(provider)
        .bind(status)
        .bind(status_code)
        .bind(prompt)
        .bind(completion)
        .bind(cost)
        .bind(latency)
        .bind(streaming)
        .execute(&db)
        .await;
        if let Err(e) = result {
            tracing::warn!("recording request event failed: {e}");
        }
    });
}
