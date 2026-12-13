use std::{collections::HashMap, sync::Arc};

use axum::{
    extract::FromRequestParts,
    http::{header, request::Parts},
};
use chrono::{DateTime, Utc};
use sqlx::{PgPool, types::Json};
use ullm_core::{
    permissions::{Permission, Role},
    tokens::sha256_hex,
};

use crate::{GatewayState, error::LlmError, limits::InFlight};

#[derive(Default)]
pub struct KeyContext {
    pub key_id: Option<i64>,
    pub user_id: Option<i32>,
    pub team_id: Option<i64>,
    key_models: Vec<String>,
    team_models: Vec<String>,
    /// The request's end user and tags (see `events::attribution`), set by the handler
    pub end_user: Option<String>,
    pub tags: Vec<String>,
    /// Guardrail names set on the key and on its team
    pub guardrails: Vec<String>,
    /// Budgets per model on the key, and what each model has spent this budget period
    model_max_budget: HashMap<String, f64>,
    model_spend: HashMap<String, f64>,
    /// This request's slot under the key's `max_parallel_requests`; freed when the last
    /// holder drops it (the recorder, for a stream that outlives the handler)
    pub in_flight: Option<Arc<InFlight>>,
}

impl KeyContext {
    pub(crate) fn master() -> Self {
        Self::default()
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

    /// May this key call `model`: allowed by its lists, and with that model's budget left?
    pub fn may_use(&self, model: &str) -> Result<(), LlmError> {
        if !self.allows_model(model) {
            return Err(LlmError::model_not_allowed(model));
        }
        let spend = self.model_spend.get(model).copied().unwrap_or(0.0);
        match self.model_max_budget.get(model) {
            Some(&max) if spend >= max => Err(LlmError::budget_exceeded(format!(
                "This key's budget of ${max:.2} for {model} is used up"
            ))),
            _ => Ok(()),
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
    max_parallel_requests: Option<i32>,
    model_max_budget: Json<HashMap<String, f64>>,
    model_spend: Json<HashMap<String, f64>>,
    guardrails: Vec<String>,
    team_guardrails: Option<Vec<String>>,
}

const KEY_QUERY: &str = "
    SELECT k.id, k.user_id, k.team_id, k.models, k.expires_at, k.blocked,
           k.max_budget AS key_max_budget, k.spend AS key_spend, k.rpm_limit, k.tpm_limit,
           u.role, u.is_active AS user_active, u.max_budget AS user_max_budget, u.spend AS user_spend,
           t.models AS team_models, t.blocked AS team_blocked,
           t.max_budget AS team_max_budget, t.spend AS team_spend,
           t.rpm_limit AS team_rpm_limit, t.tpm_limit AS team_tpm_limit,
           k.max_parallel_requests, k.model_max_budget, k.model_spend,
           k.guardrails, t.guardrails AS team_guardrails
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

    fn into_context(self, in_flight: Option<InFlight>) -> KeyContext {
        KeyContext {
            key_id: Some(self.id),
            user_id: self.user_id,
            team_id: self.team_id,
            key_models: self.models,
            team_models: self.team_models.unwrap_or_default(),
            model_max_budget: self.model_max_budget.0,
            model_spend: self.model_spend.0,
            guardrails: [self.guardrails, self.team_guardrails.unwrap_or_default()].concat(),
            in_flight: in_flight.map(Arc::new),
            ..KeyContext::default()
        }
    }
}

#[cfg(test)]
impl KeyContext {
    /// A key whose budget for `model` is used up
    pub(crate) fn out_of_budget_for(model: &str) -> Self {
        Self {
            model_max_budget: HashMap::from([(model.into(), 1.0)]),
            model_spend: HashMap::from([(model.into(), 1.0)]),
            ..Self::default()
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
        authenticate(state, key).await
    }
}

/// The master key, or a virtual key that passes its checks, taking a slot under its limits
pub(crate) async fn authenticate(state: &GatewayState, key: &str) -> Result<KeyContext, LlmError> {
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

    // Taken first: if a rate limit below rejects the request, dropping it frees the slot
    let in_flight = state
        .limiter
        .start(row.id, row.max_parallel_requests)
        .await?;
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
    Ok(row.into_context(in_flight))
}

/// A signed-in user with no key (the Playground): their spend and budget, no key limits
pub(crate) async fn for_user(state: &GatewayState, user_id: i32) -> Result<KeyContext, LlmError> {
    let (spend, max): (f64, Option<f64>) =
        sqlx::query_as("SELECT spend, max_budget FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(&state.db)
            .await
            .map_err(LlmError::internal)?
            .ok_or_else(|| LlmError::unauthorized("No such user"))?;
    within_budget("user", Some(spend), max)?;
    Ok(KeyContext {
        user_id: Some(user_id),
        ..KeyContext::master()
    })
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
            key_models: key.iter().map(|s| s.to_string()).collect(),
            team_models: team.iter().map(|s| s.to_string()).collect(),
            ..KeyContext::default()
        }
    }

    #[test]
    fn per_model_budgets() {
        let key = KeyContext {
            model_max_budget: HashMap::from([("gpt".into(), 5.0), ("claude".into(), 10.0)]),
            model_spend: HashMap::from([("gpt".into(), 5.0), ("claude".into(), 9.0)]),
            ..ctx(&[], &[])
        };
        assert!(key.may_use("gpt").is_err(), "spent its $5");
        assert!(key.may_use("claude").is_ok(), "$1 left");
        assert!(key.may_use("other").is_ok(), "no budget of its own");
        assert!(
            ctx(&["claude"], &[]).may_use("gpt").is_err(),
            "not on the allowlist"
        );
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

    /// A team member's key: an active InternalUser on a team, with the budgets we pass in.
    fn member_key(
        user_spend: f64,
        user_max: Option<f64>,
        team_spend: f64,
        team_max: Option<f64>,
    ) -> KeyRow {
        KeyRow {
            id: 1,
            user_id: Some(1),
            team_id: Some(1),
            models: vec![],
            expires_at: None,
            blocked: false,
            key_max_budget: None,
            key_spend: 0.0,
            rpm_limit: None,
            tpm_limit: None,
            role: Some(Role::InternalUser),
            user_active: Some(true),
            user_max_budget: user_max,
            user_spend: Some(user_spend),
            team_models: None,
            team_blocked: Some(false),
            team_max_budget: team_max,
            team_spend: Some(team_spend),
            team_rpm_limit: None,
            team_tpm_limit: None,
            max_parallel_requests: None,
            model_max_budget: Json(HashMap::new()),
            model_spend: Json(HashMap::new()),
            guardrails: vec![],
            team_guardrails: None,
        }
    }

    #[test]
    fn team_pool_and_per_user_cap_apply_together() {
        // Team shares a $100 pool; this member is also capped at $20 of their own.
        let key =
            |user_spend, team_spend| member_key(user_spend, Some(20.0), team_spend, Some(100.0));
        // Both have room left -> allowed
        assert!(key(5.0, 50.0).check().is_ok());
        // Member used up their own $20 while the team pool still has room -> only they're blocked
        let err = key(20.0, 50.0).check().unwrap_err();
        assert!(err.message.contains("user"), "{}", err.message);
        // Team pool is used up even though this member spent little -> blocked too
        let err = key(5.0, 100.0).check().unwrap_err();
        assert!(err.message.contains("team"), "{}", err.message);
    }
}
