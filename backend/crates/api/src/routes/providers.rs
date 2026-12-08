use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde_json::json;
use sqlx::PgPool;
use ullm_core::{
    crypto::SecretBox,
    error::{AppError, AppResult},
    permissions::Permission,
};

use crate::{
    audit,
    auth::Principal,
    models::{NewProvider, Provider, UpdateProvider},
    state::AppState,
};

const PROVIDER_COLS: &str =
    "id, name, kind, base_url, api_key_last4, enabled, created_at, updated_at";

fn clean_name(name: &str) -> AppResult<&str> {
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::BadRequest("A provider needs a name".into()));
    }
    Ok(name)
}

/// No trailing slash: request paths are appended to it
fn clean_base_url(url: &str) -> AppResult<String> {
    let url = url.trim().trim_end_matches('/');
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(AppError::BadRequest(
            "base_url must start with https:// or http://".into(),
        ));
    }
    Ok(url.to_string())
}

/// (encrypted key, last 4 characters), or `None` for an empty key
fn seal(secrets: &SecretBox, key: &str) -> Option<(String, String)> {
    let key = key.trim();
    if key.is_empty() {
        return None;
    }
    let last4 = key
        .chars()
        .skip(key.chars().count().saturating_sub(4))
        .collect();
    Some((secrets.encrypt(key), last4))
}

/// List providers
#[utoipa::path(get, path = "/api/v1/providers", tag = "providers",
    responses((status = 200, body = Vec<Provider>), (status = 403, description = "Needs `settings:read`")))]
pub async fn list_providers(
    State(db): State<PgPool>,
    p: Principal,
) -> AppResult<Json<Vec<Provider>>> {
    p.require(Permission::SettingsRead)?;
    let sql = format!("SELECT {PROVIDER_COLS} FROM providers ORDER BY name");
    Ok(Json(
        sqlx::query_as::<_, Provider>(&sql).fetch_all(&db).await?,
    ))
}

/// Add a provider
#[utoipa::path(post, path = "/api/v1/providers", tag = "providers", request_body = NewProvider,
    responses((status = 201, body = Provider), (status = 409, description = "Name taken")))]
pub async fn create_provider(
    State(state): State<AppState>,
    p: Principal,
    Json(body): Json<NewProvider>,
) -> AppResult<(StatusCode, Json<Provider>)> {
    p.require(Permission::SettingsWrite)?;
    let name = clean_name(&body.name)?;
    let base_url = clean_base_url(&body.base_url)?;
    let sealed = body
        .api_key
        .as_deref()
        .and_then(|k| seal(&state.secrets, k));
    let (encrypted, last4) = sealed.unzip();

    let sql = format!(
        "INSERT INTO providers (name, kind, base_url, api_key_encrypted, api_key_last4, enabled)
         VALUES ($1, $2, $3, $4, $5, $6) RETURNING {PROVIDER_COLS}"
    );
    let provider = sqlx::query_as::<_, Provider>(&sql)
        .bind(name)
        .bind(body.kind)
        .bind(&base_url)
        .bind(encrypted)
        .bind(last4)
        .bind(body.enabled.unwrap_or(true))
        .fetch_one(&state.db)
        .await?;
    // Never the key itself
    let details = json!({ "name": name, "kind": body.kind, "base_url": base_url,
                          "has_api_key": provider.api_key_last4.is_some() });
    audit::record(
        &state.db,
        &p,
        "provider.create",
        format!("provider:{}", provider.id),
        details,
    )
    .await;
    Ok((StatusCode::CREATED, Json(provider)))
}

/// Change a provider
#[utoipa::path(patch, path = "/api/v1/providers/{id}", tag = "providers", request_body = UpdateProvider,
    params(("id" = i64, Path)), responses((status = 200, body = Provider), (status = 404, description = "Not found")))]
pub async fn update_provider(
    State(state): State<AppState>,
    p: Principal,
    Path(id): Path<i64>,
    Json(body): Json<UpdateProvider>,
) -> AppResult<Json<Provider>> {
    p.require(Permission::SettingsWrite)?;
    let name = body.name.as_deref().map(clean_name).transpose()?;
    let base_url = body.base_url.as_deref().map(clean_base_url).transpose()?;
    let key_changed = body.api_key.is_some();
    let (encrypted, last4) = body
        .api_key
        .as_deref()
        .and_then(|k| seal(&state.secrets, k))
        .unzip();

    let sql = format!(
        "UPDATE providers SET name = COALESCE($2, name), kind = COALESCE($3, kind),
             base_url = COALESCE($4, base_url), enabled = COALESCE($5, enabled),
             api_key_encrypted = CASE WHEN $6 THEN $7 ELSE api_key_encrypted END,
             api_key_last4 = CASE WHEN $6 THEN $8 ELSE api_key_last4 END,
             updated_at = now()
         WHERE id = $1 RETURNING {PROVIDER_COLS}"
    );
    let provider = sqlx::query_as::<_, Provider>(&sql)
        .bind(id)
        .bind(name)
        .bind(body.kind)
        .bind(&base_url)
        .bind(body.enabled)
        .bind(key_changed)
        .bind(encrypted)
        .bind(last4)
        .fetch_optional(&state.db)
        .await?
        .ok_or(AppError::NotFound)?;
    let details = json!({ "name": name, "kind": body.kind, "base_url": base_url,
                          "enabled": body.enabled, "api_key_changed": key_changed });
    audit::record(
        &state.db,
        &p,
        "provider.update",
        format!("provider:{id}"),
        details,
    )
    .await;
    Ok(Json(provider))
}

/// Delete a provider (only once no model uses it)
#[utoipa::path(delete, path = "/api/v1/providers/{id}", tag = "providers",
    params(("id" = i64, Path)),
    responses((status = 204, description = "Deleted"), (status = 400, description = "Models still use it")))]
pub async fn delete_provider(
    State(db): State<PgPool>,
    p: Principal,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    p.require(Permission::SettingsWrite)?;
    let deleted = sqlx::query("DELETE FROM providers WHERE id = $1")
        .bind(id)
        .execute(&db)
        .await
        .map_err(|e| match &e {
            sqlx::Error::Database(d) if d.is_foreign_key_violation() => AppError::BadRequest(
                "Models still use this provider: delete them or move them to another provider first".into(),
            ),
            _ => e.into(),
        })?
        .rows_affected();
    if deleted == 0 {
        return Err(AppError::NotFound);
    }
    audit::record(
        &db,
        &p,
        "provider.delete",
        format!("provider:{id}"),
        json!({}),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}
