use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use sqlx::PgPool;

use crate::{
    auth::{
        password,
        permissions::{Permission, Role},
        session::CurrentUser,
    },
    error::{AppError, AppResult},
    models::{NewUser, UpdateUser, User},
};

/// Advisory lock key that serializes role / active changes (see `update_user`)
const USER_ACCESS_LOCK: i64 = 0x756c6c6d_75736572; // "ullmuser"

/// List all users
#[utoipa::path(
    get,
    path = "/api/v1/users",
    tag = "users",
    security(("session" = [])),
    responses(
        (status = 200, description = "All users", body = Vec<User>),
        (status = 401, description = "Not signed in", body = String, content_type = "text/plain"),
        (status = 403, description = "Needs `users:read`", body = String, content_type = "text/plain"),
    )
)]
pub async fn list_users(State(db): State<PgPool>, me: CurrentUser) -> AppResult<Json<Vec<User>>> {
    me.require(Permission::UsersRead)?;
    let users = sqlx::query_as::<_, User>(
        "SELECT id, name, email, role, is_active, created_at FROM users ORDER BY id",
    )
    .fetch_all(&db)
    .await?;
    Ok(Json(users))
}

/// Create a user
#[utoipa::path(
    post,
    path = "/api/v1/users",
    tag = "users",
    security(("session" = [])),
    request_body = NewUser,
    responses(
        (status = 201, description = "User created", body = User),
        (status = 400, description = "Invalid name, email or password", body = String, content_type = "text/plain"),
        (status = 401, description = "Not signed in", body = String, content_type = "text/plain"),
        (status = 403, description = "Needs `users:write`", body = String, content_type = "text/plain"),
        (status = 409, description = "Email already exists", body = String, content_type = "text/plain"),
    )
)]
pub async fn create_user(
    State(db): State<PgPool>,
    me: CurrentUser,
    Json(body): Json<NewUser>,
) -> AppResult<(StatusCode, Json<User>)> {
    me.require(Permission::UsersWrite)?;
    let name = body.name.trim();
    let email = body.email.trim().to_lowercase();
    if name.is_empty() {
        return Err(AppError::BadRequest("Name is required".into()));
    }
    if !email.contains('@') {
        return Err(AppError::BadRequest("Enter a valid email address".into()));
    }
    password::validate(&body.password)?;

    let hash = password::hash(body.password).await?;
    let user = sqlx::query_as::<_, User>(
        "INSERT INTO users (name, email, password_hash, role) VALUES ($1, $2, $3, $4)
         RETURNING id, name, email, role, is_active, created_at",
    )
    .bind(name)
    .bind(email)
    .bind(hash)
    .bind(body.role)
    .fetch_one(&db)
    .await?;
    Ok((StatusCode::CREATED, Json(user)))
}

/// Change a user's role and/or activate or deactivate them
///
/// Either change signs the user out everywhere. You can't demote or deactivate yourself,
/// and the last active admin can't be demoted or deactivated.
#[utoipa::path(
    patch,
    path = "/api/v1/users/{id}",
    tag = "users",
    security(("session" = [])),
    params(("id" = i32, Path, description = "User id")),
    request_body = UpdateUser,
    responses(
        (status = 200, description = "Updated user", body = User),
        (status = 400, description = "Would demote or deactivate yourself, or leave no active admin", body = String, content_type = "text/plain"),
        (status = 401, description = "Not signed in", body = String, content_type = "text/plain"),
        (status = 403, description = "Needs `users:write`", body = String, content_type = "text/plain"),
        (status = 404, description = "No such user", body = String, content_type = "text/plain"),
    )
)]
pub async fn update_user(
    State(db): State<PgPool>,
    me: CurrentUser,
    Path(id): Path<i32>,
    Json(body): Json<UpdateUser>,
) -> AppResult<Json<User>> {
    me.require(Permission::UsersWrite)?;
    let locks_self_out = id == me.id
        && (body.is_active == Some(false)
            || body.role.is_some_and(|r| !r.has(Permission::UsersWrite)));
    if locks_self_out {
        return Err(AppError::BadRequest(
            "You can't demote or deactivate yourself".into(),
        ));
    }

    #[derive(sqlx::FromRow)]
    struct Updated {
        #[sqlx(flatten)]
        user: User,
        access_changed: bool,
    }

    let mut tx = db.begin().await?;
    // One change at a time, so two admins demoting each other can't both pass the check below
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(USER_ACCESS_LOCK)
        .execute(&mut *tx)
        .await?;
    // `old` is read from the snapshot before this UPDATE, so it holds the previous values
    let updated = sqlx::query_as::<_, Updated>(
        "UPDATE users u
         SET role = COALESCE($2, u.role), is_active = COALESCE($3, u.is_active)
         FROM users old
         WHERE u.id = $1 AND old.id = $1
         RETURNING u.id, u.name, u.email, u.role, u.is_active, u.created_at,
                   (u.role <> old.role OR u.is_active <> old.is_active) AS access_changed",
    )
    .bind(id)
    .bind(body.role)
    .bind(body.is_active)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(AppError::NotFound)?;

    let admins_left: i64 =
        sqlx::query_scalar("SELECT count(*) FROM users WHERE is_active AND role = ANY($1)")
            .bind(Role::all_with(Permission::UsersWrite))
            .fetch_one(&mut *tx)
            .await?;
    if admins_left == 0 {
        // Returning drops `tx`, which rolls the update back
        return Err(AppError::BadRequest(
            "There must always be at least one active admin".into(),
        ));
    }

    if updated.access_changed {
        sqlx::query("DELETE FROM sessions WHERE user_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(Json(updated.user))
}
