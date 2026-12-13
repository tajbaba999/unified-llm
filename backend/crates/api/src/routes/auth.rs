use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::IntoResponse,
};
use serde_json::json;
use sqlx::PgPool;
use ullm_core::error::{AppError, AppResult};

use crate::{
    audit,
    auth::{Principal, password, session},
    models::{ChangePassword, LoginRequest, Me, MyTeam},
    state::AppState,
};

/// Sign in with email and password (sets the `ullm_session` cookie for 12 hours)
#[utoipa::path(post, path = "/api/v1/auth/login", tag = "auth", request_body = LoginRequest,
    responses((status = 204, description = "Signed in"), (status = 401, description = "Wrong email or password"),
              (status = 429, description = "Too many failed attempts")))]
pub async fn login(
    State(state): State<AppState>,
    Json(body): Json<LoginRequest>,
) -> AppResult<impl IntoResponse> {
    let email = body.email.trim().to_lowercase();
    state.login_limiter.check(&email).await?;

    let user: Option<(i32, Option<String>)> =
        sqlx::query_as("SELECT id, password_hash FROM users WHERE lower(email) = $1 AND is_active")
            .bind(&email)
            .fetch_optional(&state.db)
            .await?;
    let (id, hash) = user.map_or((None, None), |(id, h)| (Some(id), h));
    // Always verify (against a dummy when there's no user) so timing reveals nothing
    let ok = password::verify(&body.password, hash.as_deref());
    let Some(user_id) = id.filter(|_| ok) else {
        state.login_limiter.failed(&email).await;
        // No account to point at: keep the email tried, capped at the longest valid email
        let (target, reason) = match id {
            Some(id) => (format!("user:{id}"), "wrong_password"),
            None => (
                format!("email:{}", email.chars().take(254).collect::<String>()),
                "no_active_account",
            ),
        };
        let details = json!({ "reason": reason });
        audit::record_as(&state.db, "anonymous", "auth.login_failed", target, details).await;
        return Err(AppError::Unauthorized);
    };
    state.login_limiter.succeeded(&email).await;
    let me = format!("user:{user_id}");
    audit::record_as(&state.db, &me, "auth.login", me.clone(), json!({})).await;

    let token = session::create(&state.db, user_id).await?;
    Ok((
        StatusCode::NO_CONTENT,
        [(
            header::SET_COOKIE,
            session::cookie(&token, state.cookie_secure),
        )],
    ))
}

/// Sign out (ends this session)
#[utoipa::path(post, path = "/api/v1/auth/logout", tag = "auth", responses((status = 204, description = "Signed out")))]
pub async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<impl IntoResponse> {
    if let Some(token) = session::token_from(&headers) {
        session::delete(&state.db, token).await?;
    }
    Ok((
        StatusCode::NO_CONTENT,
        [(
            header::SET_COOKIE,
            session::clear_cookie(state.cookie_secure),
        )],
    ))
}

/// Who am I: role, permissions and teams (the dashboard shows only what this allows)
#[utoipa::path(get, path = "/api/v1/auth/me", tag = "auth",
    security(("session" = []), ("bearer" = [])),
    responses((status = 200, body = Me), (status = 401, description = "Not signed in")))]
pub async fn me(State(db): State<PgPool>, p: Principal) -> AppResult<Json<Me>> {
    let permissions = p.role.permissions().to_vec();
    let Some(id) = p.user_id else {
        return Ok(Json(Me {
            id: 0,
            name: "Master key".into(),
            email: String::new(),
            role: p.role,
            permissions,
            teams: vec![],
        }));
    };
    let (name, email): (String, String) =
        sqlx::query_as("SELECT name, email FROM users WHERE id = $1")
            .bind(id)
            .fetch_one(&db)
            .await?;
    let teams = sqlx::query_as::<_, MyTeam>(
        "SELECT t.id, t.name, m.role FROM team_members m JOIN teams t ON t.id = m.team_id
         WHERE m.user_id = $1 ORDER BY t.name",
    )
    .bind(id)
    .fetch_all(&db)
    .await?;
    Ok(Json(Me {
        id,
        name,
        email,
        role: p.role,
        permissions,
        teams,
    }))
}

/// Change your password (signs you out everywhere, including here)
#[utoipa::path(post, path = "/api/v1/auth/change-password", tag = "auth", request_body = ChangePassword,
    security(("session" = [])),
    responses((status = 204, description = "Changed"), (status = 400, description = "Wrong current password or too short")))]
pub async fn change_password(
    State(db): State<PgPool>,
    p: Principal,
    Json(body): Json<ChangePassword>,
) -> AppResult<StatusCode> {
    let id = p
        .user_id
        .ok_or_else(|| AppError::BadRequest("The master key has no password".into()))?;
    let current: Option<String> =
        sqlx::query_scalar("SELECT password_hash FROM users WHERE id = $1")
            .bind(id)
            .fetch_one(&db)
            .await?;
    if !password::verify(&body.current_password, current.as_deref()) {
        return Err(AppError::BadRequest("Current password is wrong".into()));
    }
    let new_hash = password::hash(&body.new_password)?;

    let mut tx = db.begin().await?;
    sqlx::query("UPDATE users SET password_hash = $2 WHERE id = $1")
        .bind(id)
        .bind(new_hash)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM sessions WHERE user_id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    audit::record(
        &db,
        &p,
        "auth.password_change",
        format!("user:{id}"),
        json!({}),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}
