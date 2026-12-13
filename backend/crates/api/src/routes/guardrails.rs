use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde_json::json;
use sqlx::{PgPool, types};
use ullm_core::{
    error::{AppError, AppResult},
    permissions::Permission,
};
use ullm_gateway::guardrails::GuardrailConfig;

use crate::{
    audit,
    auth::Principal,
    models::{Guardrail, NewGuardrail, UpdateGuardrail},
};

const COLS: &str = "id, name, config, default_on, created_at, updated_at";

/// Keys and teams list guardrails by name, so the names must exist
pub async fn check_names(db: &PgPool, names: &[String]) -> AppResult<()> {
    let known: Vec<String> = sqlx::query_scalar("SELECT name FROM guardrails WHERE name = ANY($1)")
        .bind(names)
        .fetch_all(db)
        .await?;
    match names.iter().find(|n| !known.contains(n)) {
        Some(n) => Err(AppError::BadRequest(format!(
            "There's no guardrail named `{n}`"
        ))),
        None => Ok(()),
    }
}

async fn check_config(db: &PgPool, config: &GuardrailConfig) -> AppResult<()> {
    config.validate().map_err(AppError::BadRequest)?;
    if let GuardrailConfig::Moderation { model } = config {
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM models WHERE name = $1)")
                .bind(model)
                .fetch_one(db)
                .await?;
        if !exists {
            return Err(AppError::BadRequest(format!(
                "There's no model `{model}`: add the moderation model on the Models page first"
            )));
        }
    }
    Ok(())
}

/// List guardrails
#[utoipa::path(get, path = "/api/v1/guardrails", tag = "guardrails",
    responses((status = 200, body = Vec<Guardrail>), (status = 403, description = "Needs `settings:read`")))]
pub async fn list_guardrails(
    State(db): State<PgPool>,
    p: Principal,
) -> AppResult<Json<Vec<Guardrail>>> {
    p.require(Permission::SettingsRead)?;
    let sql = format!("SELECT {COLS} FROM guardrails ORDER BY name");
    Ok(Json(sqlx::query_as(&sql).fetch_all(&db).await?))
}

/// Add a guardrail
#[utoipa::path(post, path = "/api/v1/guardrails", tag = "guardrails", request_body = NewGuardrail,
    responses((status = 201, body = Guardrail), (status = 400, description = "Invalid settings"),
              (status = 409, description = "Name taken")))]
pub async fn create_guardrail(
    State(db): State<PgPool>,
    p: Principal,
    Json(body): Json<NewGuardrail>,
) -> AppResult<(StatusCode, Json<Guardrail>)> {
    p.require(Permission::SettingsWrite)?;
    let name = body.name.trim();
    if name.is_empty()
        || name.len() > 64
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    {
        return Err(AppError::BadRequest(
            "A guardrail's name is up to 64 letters, digits, `-`, `_` or `.`".into(),
        ));
    }
    check_config(&db, &body.config).await?;
    let sql = format!(
        "INSERT INTO guardrails (name, config, default_on) VALUES ($1, $2, $3) RETURNING {COLS}"
    );
    let guardrail: Guardrail = sqlx::query_as(&sql)
        .bind(name)
        .bind(types::Json(&body.config))
        .bind(body.default_on.unwrap_or(false))
        .fetch_one(&db)
        .await?;
    let details =
        json!({ "name": name, "config": body.config, "default_on": guardrail.default_on });
    let target = format!("guardrail:{}", guardrail.id);
    audit::record(&db, &p, "guardrail.create", target, details).await;
    Ok((StatusCode::CREATED, Json(guardrail)))
}

/// Change a guardrail's settings, or whether it's on for everyone
#[utoipa::path(patch, path = "/api/v1/guardrails/{id}", tag = "guardrails", request_body = UpdateGuardrail,
    params(("id" = i64, Path)), responses((status = 200, body = Guardrail), (status = 404, description = "Not found")))]
pub async fn update_guardrail(
    State(db): State<PgPool>,
    p: Principal,
    Path(id): Path<i64>,
    Json(body): Json<UpdateGuardrail>,
) -> AppResult<Json<Guardrail>> {
    p.require(Permission::SettingsWrite)?;
    if let Some(config) = &body.config {
        check_config(&db, config).await?;
    }
    let sql = format!(
        "UPDATE guardrails SET config = COALESCE($2, config),
             default_on = COALESCE($3, default_on), updated_at = now()
         WHERE id = $1 RETURNING {COLS}"
    );
    let guardrail: Guardrail = sqlx::query_as(&sql)
        .bind(id)
        .bind(body.config.as_ref().map(types::Json))
        .bind(body.default_on)
        .fetch_optional(&db)
        .await?
        .ok_or(AppError::NotFound)?;
    let details = json!({ "config": body.config, "default_on": body.default_on });
    audit::record(
        &db,
        &p,
        "guardrail.update",
        format!("guardrail:{id}"),
        details,
    )
    .await;
    Ok(Json(guardrail))
}

/// Delete a guardrail; keys and teams that list it stop using it
#[utoipa::path(delete, path = "/api/v1/guardrails/{id}", tag = "guardrails",
    params(("id" = i64, Path)), responses((status = 204, description = "Deleted"), (status = 404, description = "Not found")))]
pub async fn delete_guardrail(
    State(db): State<PgPool>,
    p: Principal,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    p.require(Permission::SettingsWrite)?;
    let mut tx = db.begin().await?;
    let name: String = sqlx::query_scalar("DELETE FROM guardrails WHERE id = $1 RETURNING name")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(AppError::NotFound)?;
    for table in ["api_keys", "teams"] {
        let sql = format!(
            "UPDATE {table} SET guardrails = array_remove(guardrails, $1) WHERE $1 = ANY(guardrails)"
        );
        sqlx::query(&sql).bind(&name).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    let details = json!({ "name": name });
    audit::record(
        &db,
        &p,
        "guardrail.delete",
        format!("guardrail:{id}"),
        details,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}
