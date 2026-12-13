use axum::{
    extract::FromRequestParts,
    http::{header, request::Parts},
};
use chrono::{DateTime, Utc};
use sqlx::PgPool;
use ullm_core::{
    permissions::{Permission, Role},
    tokens::sha256_hex,
};

use crate::{GatewayState, error::LlmError};

pub struct KeyContext {
    pub key_id: Option<i64>,
    pub user_id: Option<i32>,
    pub team_id: Option<i64>,
    key_models: Vec<String>,
    team_models: Vec<String>,
    /// The request's end user and tags (see `events::attribution`), set by the handler
    pub end_user: Option<String>,
    pub tags: Vec<String>,
}

impl KeyContext {
    fn master() -> Self {
        Self {
            key_id: None,
            user_id: None,
            team_id: None,
            key_models: vec![],
            team_models: vec![],
            end_user: None,
            tags: vec![],
        }
    }

    /// Empty list = no restriction. Entries may be exact (`openai/gpt-4o`),
    /// a whole provider (`openai/*`) or everything (`*`). A key can narrow its team's list, never widen it.
    pub fn allows_model(&self, model: &str) -> bool {
        let allowed = |list: &[String]| {
            list.is_empty()
                || list.iter().any(|m| {
                    m == model
                        || m == "*"
                        || m.strip_suffix("/*").is_some_and(|provider| {
                            model
                                .strip_prefix(provider)
                                .is_some_and(|rest| rest.starts_with('/'))
                        })
                })
        };
        allowed(&self.key_models) && allowed(&self.team_models)
    }

    #[allow(dead_code)]
    pub fn required_model(&self, model: &str) -> Result<(), LlmError> {
        if self.allows_model(model) {
            Ok(())
        } else {
            Err(LlmError::model_not_allowed(model))
        }
    }
}

/// The key with its owner and team, in one query
#[derive(sqlx::FromRow)]
struct KeyRow {
    id: i64,
    user_id: Option<i32>,
    team_id: Option<i64>,
    models: Vec<String>,
    expires_at: Option<DateTime<Utc>>,
    blocked: bool,
    key_max_budget: Option<f64>,
    key_spend: f64,
    rpm_limit: Option<i32>,
    tpm_limit: Option<i32>,
    role: Option<Role>,
    user_active: Option<bool>,
    user_max_budget: Option<f64>,
    user_spend: Option<f64>,
    team_models: Option<Vec<String>>,
    team_blocked: Option<bool>,
    team_max_budget: Option<f64>,
    team_spend: Option<f64>,
    team_rpm_limit: Option<i32>,
    team_tpm_limit: Option<i32>,
}

const KEY_QUERY: &str = "
    SELECT k.id, k.user_id, k.team_id, k.models, k.expires_at, k.blocked,
           k.max_budget AS key_max_budget, k.spend AS key_spend, k.rpm_limit, k.tpm_limit,
           u.role, u.is_active AS user_active, u.max_budget AS user_max_budget, u.spend AS user_spend,
           t.models AS team_models, t.blocked AS team_blocked,
           t.max_budget AS team_max_budget, t.spend AS team_spend,
           t.rpm_limit AS team_rpm_limit, t.tpm_limit AS team_tpm_limit
    FROM api_keys k
    LEFT JOIN users u ON u.id = k.user_id
    LEFT JOIN teams t ON t.id = k.team_id
    WHERE k.key_hash = $1
       OR (k.previous_key_hash = $1 AND k.previous_key_expires_at > now())";

impl KeyRow {
    fn check(&self) -> Result<(), LlmError> {
        if self.blocked {
            return Err(LlmError::forbidden("This API key is blocked"));
        }

        if self.expires_at.is_some_and(|t| t <= Utc::now()) {
            return Err(LlmError::unauthorized("This API key has expired."));
        }

        if self.user_id.is_some() {
            if self.user_active != Some(true) {
                return Err(LlmError::unauthorized(
                    "This API key's owner is deactivated",
                ));
            }
            if !self.role.is_some_and(|r| r.has(Permission::ModelsUse)) {
                return Err(LlmError::forbidden(
                    "This API key's owner may not call models",
                ));
            }
        }
        if self.team_blocked == Some(true) {
            return Err(LlmError::forbidden("This API key's team is blocked"));
        }

        within_budget("key", Some(self.key_spend), self.key_max_budget)?;
        within_budget("user", self.user_spend, self.user_max_budget)?;
        within_budget("team", self.team_spend, self.team_max_budget)
    }

    fn into_context(self) -> KeyContext {
        KeyContext {
            key_id: Some(self.id),
            user_id: self.user_id,
            team_id: self.team_id,
            key_models: self.models,
            team_models: self.team_models.unwrap_or_default(),
            end_user: None,
            tags: vec![],
        }
    }
}

fn within_budget(what: &str, spend: Option<f64>, max: Option<f64>) -> Result<(), LlmError> {
    match (spend, max) {
        (Some(spend), Some(max)) if spend >= max => Err(LlmError::budget_exceeded(format!(
            "The {what}'s budget of ${max:.2} is used up"
        ))),
        _ => Ok(()),
    }
}

/// `Authorization: Bearer <key>` (OpenAI SDKs) or `x-api-key: <key>` (Anthropic SDKs)
fn presented_key(parts: &Parts) -> Option<&str> {
    let headers = &parts.headers;
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .or_else(|| headers.get("x-api-key").and_then(|v| v.to_str().ok()))
        .map(str::trim)
        .filter(|k| !k.is_empty())
}
impl FromRequestParts<GatewayState> for KeyContext {
    type Rejection = LlmError;

    async fn from_request_parts(parts: &mut Parts, state: &GatewayState) -> Result<Self, LlmError> {
        let key = presented_key(parts).ok_or_else(|| {
            LlmError::unauthorized("Missing API key: send `Authorization: Bearer <key>`")
        })?;
        let hash = sha256_hex(key);

        if state.master_key_hash.as_deref() == Some(hash.as_str()) {
            return Ok(KeyContext::master());
        }

        let row: KeyRow = sqlx::query_as(KEY_QUERY)
            .bind(&hash)
            .fetch_optional(&state.db)
            .await
            .map_err(LlmError::internal)?
            .ok_or_else(|| LlmError::unauthorized("Invalid API key"))?;
        row.check()?;

        state
            .limiter
            .check(&format!("key:{}", row.id), row.rpm_limit, row.tpm_limit)
            .await?;
        if let Some(team_id) = row.team_id {
            state
                .limiter
                .check(
                    &format!("team:{team_id}"),
                    row.team_rpm_limit,
                    row.team_tpm_limit,
                )
                .await?;
        }
        touch(state.db.clone(), row.id);
        Ok(row.into_context())
    }
}

fn touch(db: PgPool, key_id: i64) {
    tokio::spawn(async move {
        let result = sqlx::query("UPDATE api_keys SET last_used_at = now() WHERE id = $1")
            .bind(key_id)
            .execute(&db)
            .await;
        if let Err(e) = result {
            tracing::warn!("updating last_used_at failed: {e}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(key: &[&str], team: &[&str]) -> KeyContext {
        KeyContext {
            key_id: Some(1),
            user_id: None,
            team_id: None,
            key_models: key.iter().map(|s| s.to_string()).collect(),
            team_models: team.iter().map(|s| s.to_string()).collect(),
            end_user: None,
            tags: vec![],
        }
    }

    #[test]
    fn model_allowlists() {
        assert!(ctx(&[], &[]).allows_model("openai/gpt-4o"));
        assert!(ctx(&["openai/*"], &[]).allows_model("openai/gpt-4o"));
        assert!(!ctx(&["openai/*"], &[]).allows_model("openaiX/gpt-4o"));
        assert!(!ctx(&["openai/gpt-4o"], &[]).allows_model("anthropic/claude-x"));
        // The key can't escape its team's list
        assert!(!ctx(&["*"], &["openai/*"]).allows_model("anthropic/claude-x"));
    }
}
