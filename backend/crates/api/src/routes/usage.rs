use axum::{
    Json,
    extract::{Query, State},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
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
    // Admins/viewers see all; everyone else only their own rows.
    let scope: Option<i32> = if p.has(Permission::UsageReadAll) {
        None
    } else {
        p.require(Permission::UsageReadOwn)?;
        Some(p.user_id.ok_or(AppError::Forbidden)?)
    };
    let days = range.days.unwrap_or(7).clamp(1, 365) as i32;

    let totals = sqlx::query_as::<_, Totals>(&format!(
        "SELECT count(*)::int8 AS requests,
                count(*) FILTER (WHERE status <> 'success')::int8 AS errors,
                COALESCE(sum(prompt_tokens), 0)::int8 AS prompt_tokens,
                COALESCE(sum(completion_tokens), 0)::int8 AS completion_tokens,
                COALESCE(sum(cost_usd), 0)::float8 AS cost_usd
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
