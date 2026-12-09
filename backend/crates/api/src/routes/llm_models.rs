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
    models::{LlmModel, NewLlmModel, UpdateLlmModel},
};

const MODEL_COLS: &str = "id, name, provider_id, upstream_model, fallbacks, \
                          input_cost_per_mtok, output_cost_per_mtok, enabled, created_at";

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

/// Add a model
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

    let sql = format!(
        "INSERT INTO models (name, provider_id, upstream_model, fallbacks,
                             input_cost_per_mtok, output_cost_per_mtok, enabled)
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING {MODEL_COLS}"
    );
    let model = sqlx::query_as::<_, LlmModel>(&sql)
        .bind(name)
        .bind(body.provider_id)
        .bind(upstream)
        .bind(body.fallbacks.unwrap_or_default())
        .bind(body.input_cost_per_mtok)
        .bind(body.output_cost_per_mtok)
        .bind(body.enabled.unwrap_or(true))
        .fetch_one(&db)
        .await
        .map_err(no_such_provider)?;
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

/// Change a model's provider, upstream name, fallbacks, prices or enabled state
#[utoipa::path(patch, path = "/api/v1/models/{id}", tag = "models", request_body = UpdateLlmModel,
    params(("id" = i64, Path)), responses((status = 200, body = LlmModel), (status = 404, description = "Not found")))]
pub async fn update_model(
    State(db): State<PgPool>,
    p: Principal,
    Path(id): Path<i64>,
    Json(body): Json<UpdateLlmModel>,
) -> AppResult<Json<LlmModel>> {
    p.require(Permission::SettingsWrite)?;
    let upstream = body.upstream_model.as_deref().map(str::trim);
    if upstream == Some("") {
        return Err(AppError::BadRequest("upstream_model can't be empty".into()));
    }
    check_costs([body.input_cost_per_mtok, body.output_cost_per_mtok])?;

    let sql = format!(
        "UPDATE models SET provider_id = COALESCE($2, provider_id),
             upstream_model = COALESCE($3, upstream_model), fallbacks = COALESCE($4, fallbacks),
             input_cost_per_mtok = COALESCE($5, input_cost_per_mtok),
             output_cost_per_mtok = COALESCE($6, output_cost_per_mtok),
             enabled = COALESCE($7, enabled)
         WHERE id = $1 RETURNING {MODEL_COLS}"
    );
    let model = sqlx::query_as::<_, LlmModel>(&sql)
        .bind(id)
        .bind(body.provider_id)
        .bind(upstream)
        .bind(&body.fallbacks)
        .bind(body.input_cost_per_mtok)
        .bind(body.output_cost_per_mtok)
        .bind(body.enabled)
        .fetch_optional(&db)
        .await
        .map_err(no_such_provider)?
        .ok_or(AppError::NotFound)?;
    let details = json!({ "provider_id": body.provider_id, "upstream_model": upstream,
                          "fallbacks": body.fallbacks, "enabled": body.enabled });
    audit::record(&db, &p, "model.update", format!("model:{id}"), details).await;
    Ok(Json(model))
}

/// Delete a model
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
