use axum::{
    extract::FromRequestParts,
    http::{header, request::Parts},
};
use ullm_core::{
    error::{AppError, AppResult},
    permissions::{Permission, Role},
    tokens::sha256_hex,
};

use crate::{auth::session, state::AppState};

/// Who is calling the admin API: a signed-in user, or the master key (`user_id: None`).
/// Handlers check permissions on it, never the role itself.
pub struct Principal {
    pub user_id: Option<i32>,
    pub role: Role,
}

impl Principal {
    pub fn has(&self, p: Permission) -> bool {
        self.role.has(p)
    }

    pub fn require(&self, p: Permission) -> AppResult<()> {
        if self.has(p) {
            Ok(())
        } else {
            Err(AppError::Forbidden)
        }
    }

    /// Is the caller this user?
    pub fn is(&self, user_id: i32) -> bool {
        self.user_id == Some(user_id)
    }

    /// How the audit log names the caller: `master_key` or `user:5`
    pub fn actor(&self) -> String {
        match self.user_id {
            Some(id) => format!("user:{id}"),
            None => "master_key".into(),
        }
    }
}

/// `Authorization: Bearer <master key>`, or the `ullm_session` cookie. Anything else is 401.
impl FromRequestParts<AppState> for Principal {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> AppResult<Self> {
        let bearer = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "));
        if let Some(key) = bearer {
            return match &state.master_key_hash {
                Some(hash) if *hash == sha256_hex(key.trim()) => Ok(Self {
                    user_id: None,
                    role: Role::ProxyAdmin,
                }),
                _ => Err(AppError::Unauthorized),
            };
        }

        let token = session::token_from(&parts.headers).ok_or(AppError::Unauthorized)?;
        let (user_id, role): (i32, Role) = sqlx::query_as(
            "SELECT u.id, u.role FROM sessions s JOIN users u ON u.id = s.user_id
             WHERE s.token_hash = $1 AND s.expires_at > now() AND u.is_active",
        )
        .bind(sha256_hex(token))
        .fetch_optional(&state.db)
        .await?
        .ok_or(AppError::Unauthorized)?;
        Ok(Self {
            user_id: Some(user_id),
            role,
        })
    }
}
