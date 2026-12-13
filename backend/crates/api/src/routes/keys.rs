use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use std::collections::HashMap;

use chrono::{Duration, Utc};
use serde_json::json;
use sqlx::{PgPool, types};
use ullm_core::{
    error::{AppError, AppResult},
    permissions::{Permission, TeamRole},
    tokens,
};

use crate::{
    audit,
    auth::{self, Principal},
    budget,
    models::{ApiKey, CreatedApiKey, NewApiKey, RegenerateApiKey, UpdateApiKey},
    routes::guardrails,
};

const KEY_COLS: &str = "id, name, key_prefix, user_id, team_id, models, max_budget, spend, \
                        budget_duration, budget_reset_at, rpm_limit, tpm_limit, expires_at, \
                        blocked, last_used_at, created_at, previous_key_expires_at, \
                        max_parallel_requests, model_max_budget, model_spend, guardrails";

/// At least one request in progress at a time, and per-model budgets that are real amounts
fn check_limits(
    max_parallel: Option<i32>,
    model_budgets: Option<&HashMap<String, f64>>,
) -> AppResult<()> {
    if max_parallel.is_some_and(|n| n < 1) {
        return Err(AppError::BadRequest(
            "max_parallel_requests must be at least 1".into(),
        ));
    }
    for (model, max) in model_budgets.into_iter().flatten() {
        if model.trim().is_empty() || !max.is_finite() || *max < 0.0 {
            return Err(AppError::BadRequest(format!(
                "Per-model budget `{model}: {max}` isn't valid: use a model name and an amount of 0 or more"
            )));
        }
    }
    Ok(())
}

/// May the caller change or delete this key?
/// Admins: any key. Owners: their own. Team admins: their team's keys.
async fn require_key_manager(db: &PgPool, p: &Principal, key_id: i64) -> AppResult<()> {
    if p.has(Permission::KeysWriteAll) {
        return Ok(());
    }
    let (user_id, team_id): (Option<i32>, Option<i64>) =
        sqlx::query_as("SELECT user_id, team_id FROM api_keys WHERE id = $1")
            .bind(key_id)
            .fetch_optional(db)
            .await?
            .ok_or(AppError::NotFound)?;
    if user_id.is_some_and(|u| p.is(u)) && p.has(Permission::KeysWriteOwn) {
        return Ok(());
    }
    if let Some(team_id) = team_id
        && auth::is_team_admin(db, p, team_id).await?
    {
        return Ok(());
    }
    Err(AppError::Forbidden)
}

/// A team key may only narrow the team's model list, never widen it
async fn check_models_within_team(db: &PgPool, team_id: i64, models: &[String]) -> AppResult<()> {
    let team_models: Vec<String> = sqlx::query_scalar("SELECT models FROM teams WHERE id = $1")
        .bind(team_id)
        .fetch_optional(db)
        .await?
        .ok_or(AppError::NotFound)?;
    if !team_models.is_empty() && models.iter().any(|m| !team_models.contains(m)) {
        return Err(AppError::BadRequest(format!(
            "This team only allows these models: {}",
            team_models.join(", ")
        )));
    }
    Ok(())
}

/// List keys: all of them with `keys:read:all`, otherwise yours plus your teams' (as team admin)
#[utoipa::path(get, path = "/api/v1/keys", tag = "keys", responses((status = 200, body = Vec<ApiKey>)))]
pub async fn list_keys(State(db): State<PgPool>, p: Principal) -> AppResult<Json<Vec<ApiKey>>> {
    let keys = if p.has(Permission::KeysReadAll) {
        let sql = format!("SELECT {KEY_COLS} FROM api_keys ORDER BY created_at DESC");
        sqlx::query_as::<_, ApiKey>(&sql).fetch_all(&db).await?
    } else {
        p.require(Permission::KeysReadOwn)?;
        let sql = format!(
            "SELECT {KEY_COLS} FROM api_keys
             WHERE user_id = $1
                OR team_id IN (SELECT team_id FROM team_members WHERE user_id = $1 AND role = 'team_admin')
             ORDER BY created_at DESC"
        );
        sqlx::query_as::<_, ApiKey>(&sql)
            .bind(p.user_id)
            .fetch_all(&db)
            .await?
    };
    Ok(Json(keys))
}

/// Generate a virtual key. The full key is in the response only this once.
#[utoipa::path(post, path = "/api/v1/keys", tag = "keys", request_body = NewApiKey,
    responses((status = 201, body = CreatedApiKey), (status = 403, description = "Not allowed to create this key")))]
pub async fn create_key(
    State(db): State<PgPool>,
    p: Principal,
    Json(body): Json<NewApiKey>,
) -> AppResult<(StatusCode, Json<CreatedApiKey>)> {
    let name = body.name.trim();
    if name.is_empty() {
        return Err(AppError::BadRequest("A key needs a name".into()));
    }
    if body.service_account && body.team_id.is_none() {
        return Err(AppError::BadRequest(
            "A service-account key needs a team_id".into(),
        ));
    }
    let user_id = if body.service_account {
        None
    } else {
        body.user_id.or(p.user_id)
    };
    if user_id.is_none() && body.team_id.is_none() {
        return Err(AppError::BadRequest(
            "A key needs an owner: a user, a team, or both".into(),
        ));
    }
    let for_self = user_id.is_some_and(|u| p.is(u));
    let admin = p.has(Permission::KeysWriteAll);

    if let Some(team_id) = body.team_id {
        let role = auth::team_role(&db, &p, team_id).await?;
        let team_admin = matches!(role, Some(TeamRole::TeamAdmin));
        let member_for_self = for_self && role.is_some() && p.has(Permission::KeysWriteOwn);
        if !(admin || team_admin || member_for_self) {
            return Err(AppError::Forbidden);
        }
        // Team admins may create keys for teammates, not for strangers
        if let (Some(owner), false, false) = (user_id, admin, for_self) {
            let on_team: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM team_members WHERE team_id = $1 AND user_id = $2)",
            )
            .bind(team_id)
            .bind(owner)
            .fetch_one(&db)
            .await?;
            if !on_team {
                return Err(AppError::BadRequest("That user isn't on this team".into()));
            }
        }
        if let Some(models) = &body.models {
            check_models_within_team(&db, team_id, models).await?;
        }
    } else if !(admin || (for_self && p.has(Permission::KeysWriteOwn))) {
        return Err(AppError::Forbidden);
    }

    let expires_at = match body.expires_in_days {
        None => None,
        Some(days @ 1..=3650) => Some(Utc::now() + Duration::days(days)),
        Some(_) => {
            return Err(AppError::BadRequest(
                "expires_in_days must be 1 to 3650".into(),
            ));
        }
    };

    let duration = budget::parse(body.budget_duration.as_deref())?;
    check_limits(body.max_parallel_requests, body.model_max_budget.as_ref())?;
    let key_guardrails = body.guardrails.unwrap_or_default();
    if !key_guardrails.is_empty() {
        p.require(Permission::KeysWriteAll)?;
        guardrails::check_names(&db, &key_guardrails).await?;
    }

    let generated = tokens::generate_api_key();
    let sql = format!(
        "INSERT INTO api_keys (key_hash, key_prefix, name, user_id, team_id, models, max_budget,
                               rpm_limit, tpm_limit, expires_at, budget_duration, budget_reset_at,
                               max_parallel_requests, model_max_budget, guardrails)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10,
                 NULLIF($11, ''), now() + NULLIF($11, '')::interval, $12, $13, $14)
         RETURNING {KEY_COLS}"
    );
    let api_key = sqlx::query_as::<_, ApiKey>(&sql)
        .bind(&generated.hash)
        .bind(&generated.prefix)
        .bind(name)
        .bind(user_id)
        .bind(body.team_id)
        .bind(body.models.unwrap_or_default())
        .bind(body.max_budget)
        .bind(body.rpm_limit)
        .bind(body.tpm_limit)
        .bind(expires_at)
        .bind(duration)
        .bind(body.max_parallel_requests)
        .bind(types::Json(body.model_max_budget.unwrap_or_default()))
        .bind(&key_guardrails)
        .fetch_one(&db)
        .await?;

    audit::record(
        &db,
        &p,
        "key.create",
        format!("key:{}", api_key.id),
        json!({ "user_id": user_id, "team_id": body.team_id, "prefix": generated.prefix,
                "guardrails": key_guardrails }),
    )
    .await;
    Ok((
        StatusCode::CREATED,
        Json(CreatedApiKey {
            key: generated.key,
            api_key,
        }),
    ))
}

/// Change a key's name, models, budget or limits
#[utoipa::path(patch, path = "/api/v1/keys/{id}", tag = "keys", request_body = UpdateApiKey,
    params(("id" = i64, Path)), responses((status = 200, body = ApiKey)))]
pub async fn update_key(
    State(db): State<PgPool>,
    p: Principal,
    Path(id): Path<i64>,
    Json(body): Json<UpdateApiKey>,
) -> AppResult<Json<ApiKey>> {
    require_key_manager(&db, &p, id).await?;
    if let Some(models) = &body.models {
        let team_id: Option<i64> = sqlx::query_scalar("SELECT team_id FROM api_keys WHERE id = $1")
            .bind(id)
            .fetch_one(&db)
            .await?;
        if let Some(team_id) = team_id {
            check_models_within_team(&db, team_id, models).await?;
        }
    }
    if let Some(names) = &body.guardrails {
        // Admins only: a key's owner mustn't be able to drop the guardrails it was given
        p.require(Permission::KeysWriteAll)?;
        guardrails::check_names(&db, names).await?;
    }
    let duration = budget::parse(body.budget_duration.as_deref())?;
    check_limits(body.max_parallel_requests, body.model_max_budget.as_ref())?;
    let details = json!({ "models": body.models, "guardrails": body.guardrails, "max_budget": body.max_budget,
                          "budget_duration": duration, "rpm_limit": body.rpm_limit,
                          "max_parallel_requests": body.max_parallel_requests,
                          "model_max_budget": body.model_max_budget });
    let sql = format!(
        "UPDATE api_keys SET name = COALESCE($2, name), models = COALESCE($3, models),
             max_budget = COALESCE($4, max_budget), rpm_limit = COALESCE($5, rpm_limit),
             tpm_limit = COALESCE($6, tpm_limit),
             max_parallel_requests = COALESCE($8, max_parallel_requests),
             model_max_budget = COALESCE($9, model_max_budget),
             guardrails = COALESCE($10, guardrails),
             {}
         WHERE id = $1 RETURNING {KEY_COLS}",
        budget::set_sql(7)
    );
    let key = sqlx::query_as::<_, ApiKey>(&sql)
        .bind(id)
        .bind(body.name)
        .bind(body.models)
        .bind(body.max_budget)
        .bind(body.rpm_limit)
        .bind(body.tpm_limit)
        .bind(duration)
        .bind(body.max_parallel_requests)
        .bind(body.model_max_budget.map(types::Json))
        .bind(&body.guardrails)
        .fetch_one(&db)
        .await?;
    audit::record(&db, &p, "key.update", format!("key:{id}"), details).await;
    Ok(Json(key))
}

async fn set_blocked(
    db: &PgPool,
    p: &Principal,
    id: i64,
    blocked: bool,
) -> AppResult<Json<ApiKey>> {
    require_key_manager(db, p, id).await?;
    let sql = format!("UPDATE api_keys SET blocked = $2 WHERE id = $1 RETURNING {KEY_COLS}");
    let key = sqlx::query_as::<_, ApiKey>(&sql)
        .bind(id)
        .bind(blocked)
        .fetch_one(db)
        .await?;
    let action = if blocked { "key.block" } else { "key.unblock" };
    audit::record(db, p, action, format!("key:{id}"), json!({})).await;
    Ok(Json(key))
}

/// Give a key a new secret, keeping its name, budget, spend, limits and history. The new
/// secret is in the response only this once; the old one stops now or after `grace_hours`.
#[utoipa::path(post, path = "/api/v1/keys/{id}/regenerate", tag = "keys",
    request_body = RegenerateApiKey, params(("id" = i64, Path)),
    responses((status = 200, body = CreatedApiKey), (status = 403, description = "Not allowed to manage this key")))]
pub async fn regenerate_key(
    State(db): State<PgPool>,
    p: Principal,
    Path(id): Path<i64>,
    Json(body): Json<RegenerateApiKey>,
) -> AppResult<Json<CreatedApiKey>> {
    require_key_manager(&db, &p, id).await?;
    let grace_hours = body.grace_hours.unwrap_or(0);
    if !(0..=168).contains(&grace_hours) {
        return Err(AppError::BadRequest(
            "The grace period can be 0 to 168 hours (a week)".into(),
        ));
    }

    let generated = tokens::generate_api_key();
    // Expressions see the row before the update, so `key_hash` here is the old secret.
    // Regenerating again during a grace period drops the older secret at once.
    let sql = format!(
        "UPDATE api_keys SET key_hash = $2, key_prefix = $3,
             previous_key_hash = CASE WHEN $4 > 0 THEN key_hash END,
             previous_key_expires_at = CASE WHEN $4 > 0 THEN now() + make_interval(hours => $4) END
         WHERE id = $1 RETURNING {KEY_COLS}"
    );
    let api_key = sqlx::query_as::<_, ApiKey>(&sql)
        .bind(id)
        .bind(&generated.hash)
        .bind(&generated.prefix)
        .bind(grace_hours)
        .fetch_optional(&db)
        .await?
        .ok_or(AppError::NotFound)?;

    audit::record(
        &db,
        &p,
        "key.regenerate",
        format!("key:{id}"),
        json!({ "prefix": generated.prefix, "grace_hours": grace_hours }),
    )
    .await;
    Ok(Json(CreatedApiKey {
        key: generated.key,
        api_key,
    }))
}

/// Block a key immediately (it stays listed and can be unblocked)
#[utoipa::path(post, path = "/api/v1/keys/{id}/block", tag = "keys",
    params(("id" = i64, Path)), responses((status = 200, body = ApiKey)))]
pub async fn block_key(
    State(db): State<PgPool>,
    p: Principal,
    Path(id): Path<i64>,
) -> AppResult<Json<ApiKey>> {
    set_blocked(&db, &p, id, true).await
}

/// Unblock a key
#[utoipa::path(post, path = "/api/v1/keys/{id}/unblock", tag = "keys",
    params(("id" = i64, Path)), responses((status = 200, body = ApiKey)))]
pub async fn unblock_key(
    State(db): State<PgPool>,
    p: Principal,
    Path(id): Path<i64>,
) -> AppResult<Json<ApiKey>> {
    set_blocked(&db, &p, id, false).await
}

/// Delete a key for good
#[utoipa::path(delete, path = "/api/v1/keys/{id}", tag = "keys",
    params(("id" = i64, Path)), responses((status = 204, description = "Deleted")))]
pub async fn delete_key(
    State(db): State<PgPool>,
    p: Principal,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    require_key_manager(&db, &p, id).await?;
    sqlx::query("DELETE FROM api_keys WHERE id = $1")
        .bind(id)
        .execute(&db)
        .await?;
    audit::record(&db, &p, "key.delete", format!("key:{id}"), json!({})).await;
    Ok(StatusCode::NO_CONTENT)
}
