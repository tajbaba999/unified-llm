use axum::{
    Json,
    extract::State,
    http::{StatusCode, header},
    response::IntoResponse,
};
use sqlx::PgPool;
use ullm_core::{
    error::{AppError, AppResult},
    permissions::Role,
};

use crate::{
    auth::{
        password,
        session::{self, CurrentUser},
    },
    models::{ChangePassword, LoginRequest, Me},
    state::AppState,
};

/// Sign in with email and password
///
/// Sets the `ullm_session` cookie (HttpOnly, 12 hours).
#[utoipa::path(
    post,
    path = "/api/v1/auth/login",
    tag = "auth",
    request_body = LoginRequest,
    responses(
        (status = 200, description = "Signed in; the session cookie is set", body = Me),
        (status = 401, description = "Wrong email or password, or the account is deactivated", body = String, content_type = "text/plain"),
    )
)]
pub async fn login(
    State(state): State<AppState>,
    Json(body): Json<LoginRequest>,
) -> AppResult<impl IntoResponse> {
    #[derive(sqlx::FromRow)]
    struct Account {
        id: i32,
        name: String,
        email: String,
        role: Role,
        password_hash: Option<String>,
        is_active: bool,
    }

    let account = sqlx::query_as::<_, Account>(
        "SELECT id, name, email, role, password_hash, is_active FROM users
         WHERE lower(email) = lower($1)",
    )
    .bind(body.email.trim())
    .fetch_optional(&state.db)
    .await?;

    // Runs Argon2 even for unknown emails, and every failure is the same 401,
    // so neither the response nor its timing reveals which emails have accounts.
    let stored = account.as_ref().and_then(|a| a.password_hash.clone());
    let password_ok = password::verify(body.password, stored).await?;
    let account = match account {
        Some(a) if password_ok && a.is_active => a,
        _ => return Err(AppError::Unauthorized),
    };

    let token = session::create(&state.db, account.id).await?;
    let me = Me::new(account.id, account.name, account.email, account.role);
    Ok((
        [(
            header::SET_COOKIE,
            session::cookie(&token, state.cookie_secure),
        )],
        Json(me),
    ))
}

/// Sign out: ends this session on the server and clears the cookie
#[utoipa::path(
    post,
    path = "/api/v1/auth/logout",
    tag = "auth",
    security(("session" = [])),
    responses(
        (status = 204, description = "Signed out"),
        (status = 401, description = "Not signed in", body = String, content_type = "text/plain"),
    )
)]
pub async fn logout(
    State(state): State<AppState>,
    user: CurrentUser,
) -> AppResult<impl IntoResponse> {
    sqlx::query("DELETE FROM sessions WHERE id = $1")
        .bind(user.session_id)
        .execute(&state.db)
        .await?;
    Ok((
        StatusCode::NO_CONTENT,
        [(
            header::SET_COOKIE,
            session::clear_cookie(state.cookie_secure),
        )],
    ))
}

/// The signed-in user, with the permissions their role grants
#[utoipa::path(
    get,
    path = "/api/v1/auth/me",
    tag = "auth",
    security(("session" = [])),
    responses(
        (status = 200, description = "Current user", body = Me),
        (status = 401, description = "Not signed in", body = String, content_type = "text/plain"),
    )
)]
pub async fn me(user: CurrentUser) -> Json<Me> {
    Json(Me::new(user.id, user.name, user.email, user.role))
}

/// Change your password; signs out your other sessions
#[utoipa::path(
    post,
    path = "/api/v1/auth/change-password",
    tag = "auth",
    security(("session" = [])),
    request_body = ChangePassword,
    responses(
        (status = 204, description = "Password changed"),
        (status = 400, description = "Current password is wrong, or the new one is too short", body = String, content_type = "text/plain"),
        (status = 401, description = "Not signed in", body = String, content_type = "text/plain"),
    )
)]
pub async fn change_password(
    State(db): State<PgPool>,
    user: CurrentUser,
    Json(body): Json<ChangePassword>,
) -> AppResult<StatusCode> {
    password::validate(&body.new_password)?;

    let stored: Option<String> =
        sqlx::query_scalar("SELECT password_hash FROM users WHERE id = $1")
            .bind(user.id)
            .fetch_one(&db)
            .await?;
    if !password::verify(body.current_password, stored).await? {
        // 400, not 401: the session is valid, and a 401 would make the dashboard sign the user out
        return Err(AppError::BadRequest("Current password is incorrect".into()));
    }

    let hash = password::hash(body.new_password).await?;
    let mut tx = db.begin().await?;
    sqlx::query("UPDATE users SET password_hash = $1 WHERE id = $2")
        .bind(hash)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM sessions WHERE user_id = $1 AND id <> $2")
        .bind(user.id)
        .bind(user.session_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
