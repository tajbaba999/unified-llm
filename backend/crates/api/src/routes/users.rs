use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde_json::json;
use sqlx::PgPool;
use ullm_core::{
    error::{AppError, AppResult},
    permissions::{Permission, Role},
};

use crate::{
    audit,
    auth::{Principal, password},
    budget,
    models::{NewUser, UpdateUser, User},
};

const USER_COLS: &str = "id, name, email, role, is_active, max_budget, spend, budget_duration, \
                         budget_reset_at, created_at";

/// List users
#[utoipa::path(get, path = "/api/v1/users", tag = "users",
    responses((status = 200, body = Vec<User>), (status = 403, description = "Needs `users:read`")))]
pub async fn list_users(State(db): State<PgPool>, p: Principal) -> AppResult<Json<Vec<User>>> {
    p.require(Permission::UsersRead)?;
    let sql = format!("SELECT {USER_COLS} FROM users ORDER BY id");
    Ok(Json(sqlx::query_as::<_, User>(&sql).fetch_all(&db).await?))
}

/// Create a user
#[utoipa::path(post, path = "/api/v1/users", tag = "users", request_body = NewUser,
    responses((status = 201, body = User), (status = 409, description = "Email already exists")))]
pub async fn create_user(
    State(db): State<PgPool>,
    p: Principal,
    Json(body): Json<NewUser>,
) -> AppResult<(StatusCode, Json<User>)> {
    p.require(Permission::UsersWrite)?;
    let (name, email) = (body.name.trim(), body.email.trim());
    if name.is_empty() || !email.contains('@') {
        return Err(AppError::BadRequest(
            "Name and a valid email are required".into(),
        ));
    }
    let hash = password::hash(&body.password)?;
    let role = body.role.unwrap_or(Role::InternalUser);
    let duration = budget::parse(body.budget_duration.as_deref())?;

    let sql = format!(
        "INSERT INTO users (name, email, password_hash, role, max_budget, budget_duration, budget_reset_at)
         VALUES ($1, $2, $3, $4, $5, NULLIF($6, ''), now() + NULLIF($6, '')::interval)
         RETURNING {USER_COLS}"
    );
    let user = sqlx::query_as::<_, User>(&sql)
        .bind(name)
        .bind(email)
        .bind(hash)
        .bind(role)
        .bind(body.max_budget)
        .bind(duration)
        .fetch_one(&db)
        .await?;
    audit::record(
        &db,
        &p,
        "user.create",
        format!("user:{}", user.id),
        json!({ "email": email, "role": role }),
    )
    .await;
    Ok((StatusCode::CREATED, Json(user)))
}

/// Change a user's name, role, active state or budget
#[utoipa::path(patch, path = "/api/v1/users/{id}", tag = "users", request_body = UpdateUser,
    params(("id" = i32, Path)),
    responses((status = 200, body = User), (status = 400, description = "Would leave no active proxy_admin")))]
pub async fn update_user(
    State(db): State<PgPool>,
    p: Principal,
    Path(id): Path<i32>,
    Json(body): Json<UpdateUser>,
) -> AppResult<Json<User>> {
    p.require(Permission::UsersWrite)?;
    let duration = budget::parse(body.budget_duration.as_deref())?;
    let details = json!({ "role": body.role, "is_active": body.is_active,
                          "max_budget": body.max_budget, "budget_duration": duration });
    let access_changed = body.role.is_some() || body.is_active == Some(false);

    let mut tx = db.begin().await?;
    // One admin change at a time, so two admins can't demote each other at once
    sqlx::query("SELECT pg_advisory_xact_lock(7531)")
        .execute(&mut *tx)
        .await?;

    let was_admin: bool =
        sqlx::query_scalar("SELECT role = 'proxy_admin' AND is_active FROM users WHERE id = $1")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(AppError::NotFound)?;

    let sql = format!(
        "UPDATE users SET name = COALESCE($2, name), role = COALESCE($3, role),
                          is_active = COALESCE($4, is_active), max_budget = COALESCE($5, max_budget),
                          {}
         WHERE id = $1 RETURNING {USER_COLS}",
        budget::set_sql(6)
    );
    let user = sqlx::query_as::<_, User>(&sql)
        .bind(id)
        .bind(body.name)
        .bind(body.role)
        .bind(body.is_active)
        .bind(body.max_budget)
        .bind(duration)
        .fetch_one(&mut *tx)
        .await?;

    if was_admin {
        let admins: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM users WHERE is_active AND role = 'proxy_admin'",
        )
        .fetch_one(&mut *tx)
        .await?;
        if admins == 0 {
            return Err(AppError::BadRequest(
                "At least one active proxy_admin must remain".into(),
            ));
        }
    }
    if access_changed {
        // New role or deactivated: end their sessions so it applies right away
        sqlx::query("DELETE FROM sessions WHERE user_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;

    audit::record(&db, &p, "user.update", format!("user:{id}"), details).await;
    Ok(Json(user))
}
