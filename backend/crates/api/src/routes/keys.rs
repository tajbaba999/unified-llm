use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use sqlx::PgPool;
use ullm_core::{
    error::{AppError, AppResult},
    permissions::Permission,
    tokens::{KEY_PREFIX, sha256_hex},
};

use crate::{
    auth::{random_token, session::CurrentUser},
    models::{ApiKey, CreatedApiKey, KeyScope, KeysQuery, NewApiKey},
};

/// List API keys
///
/// With `keys:read:all` you get everyone's keys (with owner email) unless `scope=mine`;
/// with only `keys:read:own`, just your own.
#[utoipa::path(
    get,
    path = "/api/v1/keys",
    tag = "keys",
    security(("session" = [])),
    params(KeysQuery),
    responses(
        (status = 200, description = "API keys, newest first", body = Vec<ApiKey>),
        (status = 401, description = "Not signed in", body = String, content_type = "text/plain"),
        (status = 403, description = "Needs `keys:read:own` or `keys:read:all`", body = String, content_type = "text/plain"),
    )
)]
pub async fn list_keys(
    State(db): State<PgPool>,
    me: CurrentUser,
    Query(query): Query<KeysQuery>,
) -> AppResult<Json<Vec<ApiKey>>> {
    if !me.can(Permission::KeysReadOwn) && !me.can(Permission::KeysReadAll) {
        return Err(AppError::Forbidden);
    }
    let everyone = me.can(Permission::KeysReadAll) && !matches!(query.scope, Some(KeyScope::Mine));

    let keys = sqlx::query_as::<_, ApiKey>(
        "SELECT k.id, k.user_id, CASE WHEN $1 THEN u.email END AS owner_email, k.name,
                k.key_prefix, k.created_at, k.last_used_at, k.expires_at, k.revoked_at
         FROM api_keys k JOIN users u ON u.id = k.user_id
         WHERE $1 OR k.user_id = $2
         ORDER BY k.created_at DESC, k.id DESC",
    )
    .bind(everyone)
    .bind(me.id)
    .fetch_all(&db)
    .await?;
    Ok(Json(keys))
}

/// Create an API key for yourself
///
/// The full key is in this response only; the server stores just its hash.
#[utoipa::path(
    post,
    path = "/api/v1/keys",
    tag = "keys",
    security(("session" = [])),
    request_body = NewApiKey,
    responses(
        (status = 201, description = "Key created", body = CreatedApiKey),
        (status = 400, description = "Name is missing", body = String, content_type = "text/plain"),
        (status = 401, description = "Not signed in", body = String, content_type = "text/plain"),
        (status = 403, description = "Needs `keys:write:own`", body = String, content_type = "text/plain"),
    )
)]
pub async fn create_key(
    State(db): State<PgPool>,
    me: CurrentUser,
    Json(body): Json<NewApiKey>,
) -> AppResult<(StatusCode, Json<CreatedApiKey>)> {
    me.require(Permission::KeysWriteOwn)?;
    let name = body.name.trim();
    if name.is_empty() {
        return Err(AppError::BadRequest("Name is required".into()));
    }

    let key = format!("{KEY_PREFIX}{}", random_token());
    let api_key = sqlx::query_as::<_, ApiKey>(
        "INSERT INTO api_keys (user_id, name, key_prefix, key_hash) VALUES ($1, $2, $3, $4)
         RETURNING id, user_id, NULL::text AS owner_email, name, key_prefix, created_at,
                   last_used_at, expires_at, revoked_at",
    )
    .bind(me.id)
    .bind(name)
    .bind(&key[..KEY_PREFIX.len() + 4]) // e.g. sk-ullm-ab12
    .bind(sha256_hex(&key))
    .fetch_one(&db)
    .await?;
    Ok((StatusCode::CREATED, Json(CreatedApiKey { key, api_key })))
}

/// Revoke an API key
///
/// Your own key needs `keys:write:own`; anyone's needs `keys:write:all`.
/// A key you may not revoke answers 404, so its existence isn't revealed.
#[utoipa::path(
    delete,
    path = "/api/v1/keys/{id}",
    tag = "keys",
    security(("session" = [])),
    params(("id" = i64, Path, description = "Key id")),
    responses(
        (status = 204, description = "Revoked (also if it already was)"),
        (status = 401, description = "Not signed in", body = String, content_type = "text/plain"),
        (status = 403, description = "Needs `keys:write:own` or `keys:write:all`", body = String, content_type = "text/plain"),
        (status = 404, description = "No such key that you may revoke", body = String, content_type = "text/plain"),
    )
)]
pub async fn revoke_key(
    State(db): State<PgPool>,
    me: CurrentUser,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    let (own, any) = (
        me.can(Permission::KeysWriteOwn),
        me.can(Permission::KeysWriteAll),
    );
    if !own && !any {
        return Err(AppError::Forbidden);
    }

    let revoked = sqlx::query(
        "UPDATE api_keys SET revoked_at = COALESCE(revoked_at, now())
         WHERE id = $1 AND ($2 OR ($3 AND user_id = $4))",
    )
    .bind(id)
    .bind(any)
    .bind(own)
    .bind(me.id)
    .execute(&db)
    .await?
    .rows_affected();

    if revoked == 0 {
        Err(AppError::NotFound)
    } else {
        Ok(StatusCode::NO_CONTENT)
    }
}
