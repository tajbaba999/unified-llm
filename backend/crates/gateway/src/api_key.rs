use axum::{
    extract::FromRequestParts,
    http::{header, request::Parts},
};

use super::{
    permissions::{Permission, Role},
    sha256_hex,
};
use crate::{
    error::{AppError, AppResult},
    state::AppState,
};

pub const KEY_PREFIX: &str = "sk-ullm-";

/// A caller authenticated with `Authorization: Bearer <api key>` (or `MASTER_KEY`).
pub struct ApiKeyAuth {
    /// Role of the key's owner; `None` for the master key, which may do anything.
    role: Option<Role>,
}

impl ApiKeyAuth {
    pub fn require(&self, p: Permission) -> AppResult<()> {
        match self.role {
            Some(role) if !role.has(p) => Err(AppError::Forbidden),
            _ => Ok(()),
        }
    }
}

impl FromRequestParts<AppState> for ApiKeyAuth {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> AppResult<Self> {
        let key = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .ok_or(AppError::Unauthorized)?;
        let hash = sha256_hex(key.trim());

        if state.master_key_hash.as_deref() == Some(hash.as_str()) {
            return Ok(Self { role: None });
        }

        // Valid = not revoked, not expired, owner still active. Records the use in the same query.
        let role: Option<Role> = sqlx::query_scalar(
            "UPDATE api_keys k SET last_used_at = now()
             FROM users u
             WHERE k.key_hash = $1 AND k.revoked_at IS NULL
               AND (k.expires_at IS NULL OR k.expires_at > now())
               AND u.id = k.user_id AND u.is_active
             RETURNING u.role",
        )
        .bind(hash)
        .fetch_optional(&state.db)
        .await?;

        role.map(|role| Self { role: Some(role) })
            .ok_or(AppError::Unauthorized)
    }
}
