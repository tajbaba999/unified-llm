use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde_json::json;
use sqlx::PgPool;
use ullm_core::{
    error::{AppError, AppResult},
    permissions::Permission,
};

use crate::{
    audit,
    auth::Principal,
    models::{Deployment, LlmModel, NewDeployment, NewLlmModel, UpdateDeployment, UpdateLlmModel},
};

const MODEL_COLS: &str = "id, name, fallbacks, input_cost_per_mtok, output_cost_per_mtok, \
                          enabled, created_at";
const DEPLOYMENT_COLS: &str = "id, model_id, provider_id, upstream_model, weight, enabled, \
                               cooldown_until, created_at";

fn check_costs(costs: [Option<f64>; 2]) -> AppResult<()> {
    if costs.into_iter().flatten().any(|c| c < 0.0) {
        return Err(AppError::BadRequest("Costs can't be negative".into()));
    }
    Ok(())
}

fn no_such_provider(e: sqlx::Error) -> AppError {
    match &e {
        sqlx::Error::Database(d) if d.is_foreign_key_violation() => {
            AppError::BadRequest("No provider with that provider_id".into())
        }
        _ => e.into(),
    }
}

// ---------- models ----------

/// List the model catalog
// Distinct operation_id: the gateway's `/v1/models` also uses `list_models`, and
// duplicate operationIds make the merged OpenAPI doc (and its generated types) invalid.
#[utoipa::path(get, path = "/api/v1/models", tag = "models", operation_id = "list_catalog_models",
    responses((status = 200, body = Vec<LlmModel>), (status = 403, description = "Needs `settings:read`")))]
pub async fn list_models(State(db): State<PgPool>, p: Principal) -> AppResult<Json<Vec<LlmModel>>> {
    p.require(Permission::SettingsRead)?;
    let sql = format!("SELECT {MODEL_COLS} FROM models ORDER BY name");
    Ok(Json(
        sqlx::query_as::<_, LlmModel>(&sql).fetch_all(&db).await?,
    ))
}

/// Add a model (with its first deployment)
#[utoipa::path(post, path = "/api/v1/models", tag = "models", request_body = NewLlmModel,
    responses((status = 201, body = LlmModel), (status = 400, description = "Invalid, or no such provider"),
              (status = 409, description = "Name taken")))]
pub async fn create_model(
    State(db): State<PgPool>,
    p: Principal,
    Json(body): Json<NewLlmModel>,
) -> AppResult<(StatusCode, Json<LlmModel>)> {
    p.require(Permission::SettingsWrite)?;
    let (name, upstream) = (body.name.trim(), body.upstream_model.trim());
    if name.is_empty() || upstream.is_empty() {
        return Err(AppError::BadRequest(
            "name and upstream_model are required".into(),
        ));
    }
    check_costs([body.input_cost_per_mtok, body.output_cost_per_mtok])?;

    // The model and its first deployment are created together, so a model never exists unroutable.
    let mut tx = db.begin().await?;
    let model = sqlx::query_as::<_, LlmModel>(&format!(
        "INSERT INTO models (name, fallbacks, input_cost_per_mtok, output_cost_per_mtok, enabled)
         VALUES ($1, $2, $3, $4, $5) RETURNING {MODEL_COLS}"
    ))
    .bind(name)
    .bind(body.fallbacks.unwrap_or_default())
    .bind(body.input_cost_per_mtok)
    .bind(body.output_cost_per_mtok)
    .bind(body.enabled.unwrap_or(true))
    .fetch_one(&mut *tx)
    .await?; // unique(name) -> 409 via From<sqlx::Error>
    sqlx::query(
        "INSERT INTO model_deployments (model_id, provider_id, upstream_model) VALUES ($1, $2, $3)",
    )
    .bind(model.id)
    .bind(body.provider_id)
    .bind(upstream)
    .execute(&mut *tx)
    .await
    .map_err(no_such_provider)?;
    tx.commit().await?;

    let details =
        json!({ "name": name, "provider_id": body.provider_id, "upstream_model": upstream });
    audit::record(
        &db,
        &p,
        "model.create",
        format!("model:{}", model.id),
        details,
    )
    .await;
    Ok((StatusCode::CREATED, Json(model)))
}

/// Change a model's fallbacks, prices or enabled state (provider/upstream are per-deployment)
#[utoipa::path(patch, path = "/api/v1/models/{id}", tag = "models", request_body = UpdateLlmModel,
    params(("id" = i64, Path)), responses((status = 200, body = LlmModel), (status = 404, description = "Not found")))]
pub async fn update_model(
    State(db): State<PgPool>,
    p: Principal,
    Path(id): Path<i64>,
    Json(body): Json<UpdateLlmModel>,
) -> AppResult<Json<LlmModel>> {
    p.require(Permission::SettingsWrite)?;
    check_costs([body.input_cost_per_mtok, body.output_cost_per_mtok])?;

    let sql = format!(
        "UPDATE models SET fallbacks = COALESCE($2, fallbacks),
             input_cost_per_mtok = COALESCE($3, input_cost_per_mtok),
             output_cost_per_mtok = COALESCE($4, output_cost_per_mtok),
             enabled = COALESCE($5, enabled)
         WHERE id = $1 RETURNING {MODEL_COLS}"
    );
    let model = sqlx::query_as::<_, LlmModel>(&sql)
        .bind(id)
        .bind(&body.fallbacks)
        .bind(body.input_cost_per_mtok)
        .bind(body.output_cost_per_mtok)
        .bind(body.enabled)
        .fetch_optional(&db)
        .await?
        .ok_or(AppError::NotFound)?;
    let details = json!({ "fallbacks": body.fallbacks, "enabled": body.enabled });
    audit::record(&db, &p, "model.update", format!("model:{id}"), details).await;
    Ok(Json(model))
}

/// Delete a model (and its deployments)
#[utoipa::path(delete, path = "/api/v1/models/{id}", tag = "models",
    params(("id" = i64, Path)), responses((status = 204, description = "Deleted"), (status = 404, description = "Not found")))]
pub async fn delete_model(
    State(db): State<PgPool>,
    p: Principal,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    p.require(Permission::SettingsWrite)?;
    let deleted = sqlx::query("DELETE FROM models WHERE id = $1")
        .bind(id)
        .execute(&db)
        .await?
        .rows_affected();
    if deleted == 0 {
        return Err(AppError::NotFound);
    }
    audit::record(&db, &p, "model.delete", format!("model:{id}"), json!({})).await;
    Ok(StatusCode::NO_CONTENT)
}

// ---------- deployments (a model's backends) ----------

async fn model_exists(db: &PgPool, id: i64) -> AppResult<()> {
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM models WHERE id = $1)")
        .bind(id)
        .fetch_one(db)
        .await?;
    exists.then_some(()).ok_or(AppError::NotFound)
}

/// List a model's deployments
#[utoipa::path(get, path = "/api/v1/models/{id}/deployments", tag = "models",
    params(("id" = i64, Path)), responses((status = 200, body = Vec<Deployment>), (status = 404, description = "No such model")))]
pub async fn list_deployments(
    State(db): State<PgPool>,
    p: Principal,
    Path(model_id): Path<i64>,
) -> AppResult<Json<Vec<Deployment>>> {
    p.require(Permission::SettingsRead)?;
    model_exists(&db, model_id).await?;
    let sql =
        format!("SELECT {DEPLOYMENT_COLS} FROM model_deployments WHERE model_id = $1 ORDER BY id");
    Ok(Json(
        sqlx::query_as::<_, Deployment>(&sql)
            .bind(model_id)
            .fetch_all(&db)
            .await?,
    ))
}

/// Add a deployment to a model
#[utoipa::path(post, path = "/api/v1/models/{id}/deployments", tag = "models", request_body = NewDeployment,
    params(("id" = i64, Path)), responses((status = 201, body = Deployment), (status = 400, description = "Invalid, or no such provider"),
              (status = 404, description = "No such model")))]
pub async fn create_deployment(
    State(db): State<PgPool>,
    p: Principal,
    Path(model_id): Path<i64>,
    Json(body): Json<NewDeployment>,
) -> AppResult<(StatusCode, Json<Deployment>)> {
    p.require(Permission::SettingsWrite)?;
    let upstream = body.upstream_model.trim();
    if upstream.is_empty() {
        return Err(AppError::BadRequest("upstream_model is required".into()));
    }
    if body.weight.is_some_and(|w| w < 0) {
        return Err(AppError::BadRequest("weight can't be negative".into()));
    }
    model_exists(&db, model_id).await?;

    let sql = format!(
        "INSERT INTO model_deployments (model_id, provider_id, upstream_model, weight, enabled)
         VALUES ($1, $2, $3, $4, $5) RETURNING {DEPLOYMENT_COLS}"
    );
    let dep = sqlx::query_as::<_, Deployment>(&sql)
        .bind(model_id)
        .bind(body.provider_id)
        .bind(upstream)
        .bind(body.weight.unwrap_or(1))
        .bind(body.enabled.unwrap_or(true))
        .fetch_one(&db)
        .await
        .map_err(no_such_provider)?;
    audit::record(
        &db,
        &p,
        "deployment.create",
        format!("deployment:{}", dep.id),
        json!({ "model_id": model_id, "provider_id": body.provider_id, "upstream_model": upstream }),
    )
    .await;
    Ok((StatusCode::CREATED, Json(dep)))
}

/// Change a deployment's provider, upstream name, weight or enabled state
#[utoipa::path(patch, path = "/api/v1/models/{id}/deployments/{dep_id}", tag = "models", request_body = UpdateDeployment,
    params(("id" = i64, Path), ("dep_id" = i64, Path)),
    responses((status = 200, body = Deployment), (status = 400, description = "Invalid, or no such provider"), (status = 404, description = "Not found")))]
pub async fn update_deployment(
    State(db): State<PgPool>,
    p: Principal,
    Path((model_id, dep_id)): Path<(i64, i64)>,
    Json(body): Json<UpdateDeployment>,
) -> AppResult<Json<Deployment>> {
    p.require(Permission::SettingsWrite)?;
    let upstream = body.upstream_model.as_deref().map(str::trim);
    if upstream == Some("") {
        return Err(AppError::BadRequest("upstream_model can't be empty".into()));
    }
    if body.weight.is_some_and(|w| w < 0) {
        return Err(AppError::BadRequest("weight can't be negative".into()));
    }

    let sql = format!(
        "UPDATE model_deployments SET provider_id = COALESCE($3, provider_id),
             upstream_model = COALESCE($4, upstream_model), weight = COALESCE($5, weight),
             enabled = COALESCE($6, enabled)
         WHERE id = $1 AND model_id = $2 RETURNING {DEPLOYMENT_COLS}"
    );
    let dep = sqlx::query_as::<_, Deployment>(&sql)
        .bind(dep_id)
        .bind(model_id)
        .bind(body.provider_id)
        .bind(upstream)
        .bind(body.weight)
        .bind(body.enabled)
        .fetch_optional(&db)
        .await
        .map_err(no_such_provider)?
        .ok_or(AppError::NotFound)?;
    audit::record(
        &db,
        &p,
        "deployment.update",
        format!("deployment:{dep_id}"),
        json!({ "model_id": model_id }),
    )
    .await;
    Ok(Json(dep))
}

/// Remove a deployment from a model
#[utoipa::path(delete, path = "/api/v1/models/{id}/deployments/{dep_id}", tag = "models",
    params(("id" = i64, Path), ("dep_id" = i64, Path)),
    responses((status = 204, description = "Deleted"), (status = 404, description = "Not found")))]
pub async fn delete_deployment(
    State(db): State<PgPool>,
    p: Principal,
    Path((model_id, dep_id)): Path<(i64, i64)>,
) -> AppResult<StatusCode> {
    p.require(Permission::SettingsWrite)?;
    let deleted = sqlx::query("DELETE FROM model_deployments WHERE id = $1 AND model_id = $2")
        .bind(dep_id)
        .bind(model_id)
        .execute(&db)
        .await?
        .rows_affected();
    if deleted == 0 {
        return Err(AppError::NotFound);
    }
    audit::record(
        &db,
        &p,
        "deployment.delete",
        format!("deployment:{dep_id}"),
        json!({ "model_id": model_id }),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}
