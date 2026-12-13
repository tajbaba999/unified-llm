use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{AppendHeaders, IntoResponse, Redirect, Response},
};
use serde_json::json;
use sqlx::PgPool;
use ullm_core::error::{AppError, AppResult};

use crate::{
    audit,
    auth::{
        Principal, password, session,
        sso::{self, Attempt},
    },
    models::{ChangePassword, LoginRequest, Me, MyTeam, SsoReturn, SsoStart, SsoStatus},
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
    audit::record_as(
        &state.db,
        &me,
        "auth.login",
        me.clone(),
        json!({ "method": "password" }),
    )
    .await;

    let token = session::create(&state.db, user_id).await?;
    Ok((
        StatusCode::NO_CONTENT,
        [(
            header::SET_COOKIE,
            session::cookie(&token, state.cookie_secure),
        )],
    ))
}

/// Whether single sign-on is set up
#[utoipa::path(get, path = "/api/v1/auth/sso", tag = "auth", responses((status = 200, body = SsoStatus)))]
pub async fn sso_status(State(state): State<AppState>) -> Json<SsoStatus> {
    Json(SsoStatus {
        enabled: state.sso.is_some(),
    })
}

/// Start single sign-on: sends the browser to the identity provider
#[utoipa::path(get, path = "/api/v1/auth/sso/login", tag = "auth", params(SsoStart),
    responses((status = 303, description = "To the identity provider, or to `/login?sso_error=unavailable` if it can't be reached")))]
pub async fn sso_login(State(state): State<AppState>, Query(q): Query<SsoStart>) -> Response {
    let secure = state.cookie_secure;
    let Some(sso) = &state.sso else {
        return sso_failed(secure, "unavailable");
    };
    match sso.start(q.next.as_deref().unwrap_or("/")).await {
        Ok((url, attempt)) => (
            AppendHeaders([(header::SET_COOKIE, attempt.cookie(secure))]),
            Redirect::to(&url),
        )
            .into_response(),
        Err(e) => {
            tracing::warn!("SSO: {e}");
            sso_failed(secure, "unavailable")
        }
    }
}

/// Where the identity provider sends people back. Signs in the active user with the email the
/// provider verified; nobody else (access still comes from an admin).
#[utoipa::path(get, path = "/api/v1/auth/sso/callback", tag = "auth", params(SsoReturn),
    responses((status = 303, description = "Signed in (sets `ullm_session`): to the page they started from. \
        Otherwise to `/login?sso_error=` `denied`, `expired`, `no_account` or `failed`")))]
pub async fn sso_callback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<SsoReturn>,
) -> Response {
    let secure = state.cookie_secure;
    let Some(sso) = &state.sso else {
        return sso_failed(secure, "failed");
    };
    if q.error.is_some() {
        return sso_failed(secure, "denied");
    }
    // The reply must belong to an attempt started in this browser (stops forged sign-ins)
    let Some(attempt) =
        Attempt::from_headers(&headers).filter(|a| q.state.as_deref() == Some(a.state.as_str()))
    else {
        return sso_failed(secure, "expired");
    };
    let Some(code) = q.code else {
        return sso_failed(secure, "failed");
    };
    let email = match sso.finish(&code, &attempt).await {
        Ok(email) => email,
        Err(e) => {
            tracing::warn!("SSO sign-in failed: {e}");
            return sso_failed(secure, "failed");
        }
    };
    match sso_session(&state, &email).await {
        Ok(Some(token)) => (
            AppendHeaders([
                (header::SET_COOKIE, session::cookie(&token, secure)),
                (header::SET_COOKIE, sso::clear_cookie(secure)),
            ]),
            Redirect::to(&attempt.next),
        )
            .into_response(),
        Ok(None) => sso_failed(secure, "no_account"),
        Err(e) => {
            tracing::warn!("SSO sign-in failed: {e:?}");
            sso_failed(secure, "failed")
        }
    }
}

/// A session for the active user with this email (audited either way); `None` if there's none
async fn sso_session(state: &AppState, email: &str) -> AppResult<Option<String>> {
    let id: Option<i32> =
        sqlx::query_scalar("SELECT id FROM users WHERE lower(email) = $1 AND is_active")
            .bind(email)
            .fetch_optional(&state.db)
            .await?;
    let Some(id) = id else {
        let target = format!("email:{}", email.chars().take(254).collect::<String>());
        let details = json!({ "reason": "no_active_account", "method": "sso" });
        audit::record_as(&state.db, "anonymous", "auth.login_failed", target, details).await;
        return Ok(None);
    };
    let me = format!("user:{id}");
    audit::record_as(
        &state.db,
        &me,
        "auth.login",
        me.clone(),
        json!({ "method": "sso" }),
    )
    .await;
    session::create(&state.db, id).await.map(Some)
}

/// Back to the sign-in page with a reason it can explain
fn sso_failed(secure: bool, reason: &str) -> Response {
    (
        AppendHeaders([(header::SET_COOKIE, sso::clear_cookie(secure))]),
        Redirect::to(&format!("/login?sso_error={reason}")),
    )
        .into_response()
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

#[cfg(test)]
mod tests {
    use std::{sync::Arc, time::Duration};

    use axum::http::header::LOCATION;
    use ullm_core::crypto::SecretBox;

    use super::*;
    use crate::auth::{LoginLimiter, sso::Sso};

    /// No database: every path here ends before a user lookup
    fn state(sso: Option<Sso>) -> AppState {
        let db = sqlx::postgres::PgPoolOptions::new()
            .acquire_timeout(Duration::from_millis(100))
            .connect_lazy("postgres://localhost:1/none")
            .unwrap();
        AppState {
            db,
            cookie_secure: true,
            master_key_hash: None,
            login_limiter: Arc::new(LoginLimiter::new(None)),
            secrets: Arc::new(SecretBox::from_hex(&"00".repeat(32)).unwrap()),
            sso: sso.map(Arc::new),
        }
    }

    fn sent_to(r: Response) -> (u16, String) {
        (
            r.status().as_u16(),
            r.headers()[LOCATION].to_str().unwrap().to_string(),
        )
    }

    fn reply(code: &str, state: &str, error: Option<&str>) -> Query<SsoReturn> {
        Query(SsoReturn {
            code: Some(code.into()),
            state: Some(state.into()),
            error: error.map(Into::into),
        })
    }

    #[tokio::test]
    async fn sso_refuses_replies_it_didnt_ask_for() {
        // The provider is unreachable: anything that gets as far as calling it fails
        let unreachable = || {
            Sso::new(
                "http://127.0.0.1:1".into(),
                "client".into(),
                "secret".into(),
                "https://app.test/api/v1/auth/sso/callback".into(),
            )
        };
        let on = state(Some(unreachable()));
        let attempt = |s: &str| {
            let mut h = HeaderMap::new();
            // state `s`, then nonce, verifier and next ("/" in base64url)
            h.insert(
                header::COOKIE,
                format!("ullm_sso={s}.n.v.Lw").parse().unwrap(),
            );
            h
        };
        let back = |reason: &str| (303, format!("/login?sso_error={reason}"));

        // No attempt in this browser, or another one's: a forged or stale reply
        let r = sso_callback(State(on.clone()), HeaderMap::new(), reply("c", "s1", None)).await;
        assert_eq!(sent_to(r), back("expired"));
        let r = sso_callback(State(on.clone()), attempt("s2"), reply("c", "s1", None)).await;
        assert_eq!(sent_to(r), back("expired"));
        // Cancelled at the provider
        let r = sso_callback(
            State(on.clone()),
            attempt("s1"),
            reply("c", "s1", Some("access_denied")),
        )
        .await;
        assert_eq!(sent_to(r), back("denied"));
        // Matches, but the code can't be redeemed
        let r = sso_callback(State(on.clone()), attempt("s1"), reply("c", "s1", None)).await;
        let cleared = r.headers()[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .to_string();
        assert_eq!(sent_to(r), back("failed"));
        assert!(
            cleared.starts_with("ullm_sso=;"),
            "the attempt is forgotten: {cleared}"
        );

        let r = sso_login(State(on), Query(SsoStart { next: None })).await;
        assert_eq!(sent_to(r), back("unavailable"));

        let off = state(None);
        assert!(!sso_status(State(off.clone())).await.enabled);
        let r = sso_callback(State(off), attempt("s1"), reply("c", "s1", None)).await;
        assert_eq!(sent_to(r), back("failed"));
    }
}
