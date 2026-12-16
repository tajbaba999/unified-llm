use axum::{
    Json,
    extract::{Path, Query, State},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{PgPool, types};
use ullm_core::{
    error::{AppError, AppResult},
    permissions::Permission,
};
use utoipa::ToSchema;

use crate::auth::Principal;

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct Range {
    /// How many days back to include (1–365, default 7)
    pub days: Option<i64>,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct Totals {
    pub requests: i64,
    pub errors: i64,
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    pub cost_usd: f64,
    /// Requests served from the response cache (no provider call)
    pub cache_hits: i64,
    /// Rough dollars those cache hits saved (hits × average billed request cost)
    pub cache_savings: f64,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct DailyPoint {
    pub day: DateTime<Utc>,
    pub requests: i64,
    pub tokens: i64,
    pub cost_usd: f64,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct ModelUsage {
    pub model: String,
    pub requests: i64,
    pub tokens: i64,
    pub cost_usd: f64,
}

/// Usage for one end user or one tag
#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct GroupUsage {
    pub name: String,
    pub requests: i64,
    pub tokens: i64,
    pub cost_usd: f64,
}

#[derive(Serialize, ToSchema)]
pub struct Analytics {
    pub totals: Totals,
    pub daily: Vec<DailyPoint>,
    pub by_model: Vec<ModelUsage>,
    /// Top 20 by spend, from each request's `user` field
    pub by_end_user: Vec<GroupUsage>,
    /// Top 20 by spend, from `metadata.tags`. A request with several tags counts under each.
    pub by_tag: Vec<GroupUsage>,
}

/// Admins/viewers see all rows (`None`); everyone else only their own.
fn scope(p: &Principal) -> AppResult<Option<i32>> {
    if p.has(Permission::UsageReadAll) {
        return Ok(None);
    }
    p.require(Permission::UsageReadOwn)?;
    Ok(Some(p.user_id.ok_or(AppError::Forbidden)?))
}

const WINDOW: &str = "created_at >= now() - make_interval(days => $1) \
                      AND ($2::int IS NULL OR user_id = $2)";

/// Usage analytics from `request_events`: totals, a daily series, and breakdowns by model,
/// end user and tag.
/// With `usage:read:all` it covers everyone; otherwise just the caller's own requests.
#[utoipa::path(get, path = "/api/v1/usage/analytics", tag = "usage",
    params(Range),
    responses((status = 200, body = Analytics), (status = 403, description = "Needs `usage:read:own`")))]
pub async fn analytics(
    State(db): State<PgPool>,
    p: Principal,
    Query(range): Query<Range>,
) -> AppResult<Json<Analytics>> {
    let scope = scope(&p)?;
    let days = range.days.unwrap_or(7).clamp(1, 365) as i32;

    let totals = sqlx::query_as::<_, Totals>(&format!(
        "SELECT count(*)::int8 AS requests,
                count(*) FILTER (WHERE status <> 'success')::int8 AS errors,
                COALESCE(sum(prompt_tokens), 0)::int8 AS prompt_tokens,
                COALESCE(sum(completion_tokens), 0)::int8 AS completion_tokens,
                COALESCE(sum(cost_usd), 0)::float8 AS cost_usd,
                count(*) FILTER (WHERE provider = 'cache')::int8 AS cache_hits,
                COALESCE(count(*) FILTER (WHERE provider = 'cache')
                         * avg(cost_usd) FILTER (WHERE provider <> 'cache' AND status = 'success'),
                         0)::float8 AS cache_savings
         FROM request_events WHERE {WINDOW}"
    ))
    .bind(days)
    .bind(scope)
    .fetch_one(&db)
    .await?;

    let daily = sqlx::query_as::<_, DailyPoint>(&format!(
        "SELECT date_trunc('day', created_at) AS day,
                count(*)::int8 AS requests,
                COALESCE(sum(prompt_tokens + completion_tokens), 0)::int8 AS tokens,
                COALESCE(sum(cost_usd), 0)::float8 AS cost_usd
         FROM request_events WHERE {WINDOW}
         GROUP BY 1 ORDER BY 1"
    ))
    .bind(days)
    .bind(scope)
    .fetch_all(&db)
    .await?;

    let by_model = sqlx::query_as::<_, ModelUsage>(&format!(
        "SELECT model,
                count(*)::int8 AS requests,
                COALESCE(sum(prompt_tokens + completion_tokens), 0)::int8 AS tokens,
                COALESCE(sum(cost_usd), 0)::float8 AS cost_usd
         FROM request_events WHERE {WINDOW}
         GROUP BY model ORDER BY cost_usd DESC, requests DESC LIMIT 20"
    ))
    .bind(days)
    .bind(scope)
    .fetch_all(&db)
    .await?;

    let by_end_user = sqlx::query_as::<_, GroupUsage>(&format!(
        "SELECT end_user AS name,
                count(*)::int8 AS requests,
                COALESCE(sum(prompt_tokens + completion_tokens), 0)::int8 AS tokens,
                COALESCE(sum(cost_usd), 0)::float8 AS cost_usd
         FROM request_events WHERE {WINDOW} AND end_user IS NOT NULL
         GROUP BY end_user ORDER BY cost_usd DESC, requests DESC LIMIT 20"
    ))
    .bind(days)
    .bind(scope)
    .fetch_all(&db)
    .await?;

    let by_tag = sqlx::query_as::<_, GroupUsage>(&format!(
        "SELECT tag AS name,
                count(*)::int8 AS requests,
                COALESCE(sum(prompt_tokens + completion_tokens), 0)::int8 AS tokens,
                COALESCE(sum(cost_usd), 0)::float8 AS cost_usd
         FROM request_events CROSS JOIN LATERAL unnest(tags) AS tag WHERE {WINDOW}
         GROUP BY tag ORDER BY cost_usd DESC, requests DESC LIMIT 20"
    ))
    .bind(days)
    .bind(scope)
    .fetch_all(&db)
    .await?;

    Ok(Json(Analytics {
        totals,
        daily,
        by_model,
        by_end_user,
        by_tag,
    }))
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum LogStatus {
    Success,
    Error,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LogQuery {
    /// Only requests older than this id: the previous page's `next_before`
    pub before: Option<i64>,
    /// Page size (1–200, default 50)
    pub limit: Option<i64>,
    #[param(inline)]
    pub status: Option<LogStatus>,
    pub model: Option<String>,
    pub key_id: Option<i64>,
    pub end_user: Option<String>,
    pub tag: Option<String>,
}

/// One request. Names are null when the key, user or team was deleted (or for the master key).
#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct LogEntry {
    pub id: i64,
    pub created_at: DateTime<Utc>,
    pub model: String,
    pub provider: String,
    /// "success" or e.g. "error_502"
    pub status: String,
    pub status_code: i32,
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    pub cost_usd: f64,
    pub latency_ms: i64,
    pub streaming: bool,
    pub end_user: Option<String>,
    pub tags: Vec<String>,
    pub key_id: Option<i64>,
    pub key_name: Option<String>,
    pub user_id: Option<i32>,
    pub user_email: Option<String>,
    pub team_id: Option<i64>,
    pub team_name: Option<String>,
}

/// One request with what it asked and got back
#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct LogDetail {
    #[serde(flatten)]
    #[sqlx(flatten)]
    pub entry: LogEntry,
    /// The API called, e.g. `chat/completions`
    pub api: Option<String>,
    /// As the provider got it, after guardrail masking. Null when not kept: `LOG_MESSAGES=false`,
    /// blocked by a guardrail, or from before prompts were kept.
    #[schema(value_type = Option<Value>)]
    pub request: Option<types::Json<Value>>,
    #[schema(value_type = Option<Value>)]
    pub response: Option<types::Json<Value>>,
    /// What went wrong, for failed requests
    pub error: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct LogPage {
    pub items: Vec<LogEntry>,
    /// Pass as `before` for the next page; null when there are no more
    pub next_before: Option<i64>,
}

/// Request log, newest first: one row per request through the gateway (prompts and replies are
/// in each request's details). With `usage:read:all` it covers everyone; otherwise just the caller's own requests.
#[utoipa::path(get, path = "/api/v1/usage/logs", tag = "usage",
    params(LogQuery),
    responses((status = 200, body = LogPage), (status = 403, description = "Needs `usage:read:own`")))]
pub async fn logs(
    State(db): State<PgPool>,
    p: Principal,
    Query(q): Query<LogQuery>,
) -> AppResult<Json<LogPage>> {
    let scope = scope(&p)?;
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let success = q.status.map(|s| matches!(s, LogStatus::Success));

    // One extra row tells whether there's a next page
    let mut items = sqlx::query_as::<_, LogEntry>(&format!(
        "SELECT {LOG_COLUMNS}
         WHERE ($1::int8 IS NULL OR e.id < $1)
           AND ($2::int IS NULL OR e.user_id = $2)
           AND ($3::bool IS NULL OR (e.status = 'success') = $3)
           AND ($4::text IS NULL OR e.model = $4)
           AND ($5::int8 IS NULL OR e.key_id = $5)
           AND ($6::text IS NULL OR e.end_user = $6)
           AND ($7::text IS NULL OR $7 = ANY(e.tags))
         ORDER BY e.id DESC
         LIMIT $8"
    ))
    .bind(q.before)
    .bind(scope)
    .bind(success)
    .bind(q.model)
    .bind(q.key_id)
    .bind(q.end_user)
    .bind(q.tag)
    .bind(limit + 1)
    .fetch_all(&db)
    .await?;

    let next_before = if items.len() as i64 > limit {
        items.truncate(limit as usize);
        items.last().map(|e| e.id)
    } else {
        None
    };
    Ok(Json(LogPage { items, next_before }))
}

/// A log row's fields, and the tables they come from
const LOG_COLUMNS: &str = "e.id, e.created_at, e.model, e.provider, e.status, e.status_code,
    e.prompt_tokens, e.completion_tokens, e.cost_usd, e.latency_ms, e.streaming,
    e.end_user, e.tags, e.key_id, k.name AS key_name, e.user_id,
    u.email AS user_email, e.team_id, t.name AS team_name
    FROM request_events e
    LEFT JOIN api_keys k ON k.id = e.key_id
    LEFT JOIN users u ON u.id = e.user_id
    LEFT JOIN teams t ON t.id = e.team_id";

/// One request with its prompt and reply. Scoped like the log: someone else's is a 404.
#[utoipa::path(get, path = "/api/v1/usage/logs/{id}", tag = "usage",
    params(("id" = i64, Path, description = "The request's id")),
    responses((status = 200, body = LogDetail), (status = 403, description = "Needs `usage:read:own`"),
              (status = 404, description = "No such request, or not yours")))]
pub async fn log_detail(
    State(db): State<PgPool>,
    p: Principal,
    Path(id): Path<i64>,
) -> AppResult<Json<LogDetail>> {
    let scope = scope(&p)?;
    let sql = format!(
        "SELECT e.api, e.request, e.response, e.error, {LOG_COLUMNS}
         WHERE e.id = $1 AND ($2::int IS NULL OR e.user_id = $2)"
    );
    sqlx::query_as::<_, LogDetail>(&sql)
        .bind(id)
        .bind(scope)
        .fetch_optional(&db)
        .await?
        .map(Json)
        .ok_or(AppError::NotFound)
}
