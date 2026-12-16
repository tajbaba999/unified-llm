use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::types::Json;
use ullm_core::{
    llm::ProviderKind,
    permissions::{Permission, Role, TeamRole},
};
use ullm_gateway::guardrails::GuardrailConfig;
use utoipa::ToSchema;

// ---------- auth ----------

#[derive(Deserialize, ToSchema)]
pub struct LoginRequest {
    #[schema(example = "admin@example.com")]
    pub email: String,
    pub password: String,
}

#[derive(Deserialize, ToSchema)]
pub struct ChangePassword {
    pub current_password: String,
    /// At least 12 characters
    pub new_password: String,
}

/// Whether single sign-on is set up
#[derive(Serialize, ToSchema)]
pub struct SsoStatus {
    /// The sign-in page shows "Continue with SSO"
    pub enabled: bool,
}

/// Where to go after signing in, e.g. `/keys` (only paths on this site)
#[derive(Deserialize, utoipa::IntoParams)]
pub struct SsoStart {
    pub next: Option<String>,
}

/// What the identity provider sends back
#[derive(Deserialize, utoipa::IntoParams)]
pub struct SsoReturn {
    pub code: Option<String>,
    pub state: Option<String>,
    /// Set when the person cancelled or the provider refused
    pub error: Option<String>,
}

/// The caller, everything their role allows, and their teams
#[derive(Serialize, ToSchema)]
pub struct Me {
    /// 0 for the master key
    pub id: i32,
    pub name: String,
    pub email: String,
    pub role: Role,
    pub permissions: Vec<Permission>,
    pub teams: Vec<MyTeam>,
}

#[derive(sqlx::FromRow, Serialize, ToSchema)]
pub struct MyTeam {
    pub id: i64,
    pub name: String,
    pub role: TeamRole,
}

// ---------- users ----------

#[derive(sqlx::FromRow, Serialize, ToSchema)]
pub struct User {
    pub id: i32,
    pub name: String,
    pub email: String,
    pub role: Role,
    pub is_active: bool,
    pub max_budget: Option<f64>,
    pub spend: f64,
    /// How often `spend` resets to 0, e.g. `30 days`; null = never (lifetime budget)
    #[schema(example = "30 days")]
    pub budget_duration: Option<String>,
    /// When `spend` next resets
    pub budget_reset_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Deserialize, ToSchema)]
pub struct NewUser {
    pub name: String,
    pub email: String,
    /// At least 12 characters
    pub password: String,
    /// Defaults to `internal_user`
    pub role: Option<Role>,
    pub max_budget: Option<f64>,
    /// Reset `spend` every period: `30d`, `7d`, `24h`, `1mo`… `""` = never
    pub budget_duration: Option<String>,
}

/// Fields to change; omitted fields stay as they are
#[derive(Deserialize, ToSchema)]
pub struct UpdateUser {
    pub name: Option<String>,
    pub role: Option<Role>,
    pub is_active: Option<bool>,
    pub max_budget: Option<f64>,
    /// Reset `spend` every period: `30d`, `7d`, `24h`, `1mo`… `""` = never
    pub budget_duration: Option<String>,
}

// ---------- teams ----------

#[derive(sqlx::FromRow, Serialize, ToSchema)]
pub struct Team {
    pub id: i64,
    pub name: String,
    /// Empty = every model
    pub models: Vec<String>,
    pub max_budget: Option<f64>,
    pub spend: f64,
    /// How often `spend` resets to 0, e.g. `30 days`; null = never (lifetime budget)
    #[schema(example = "30 days")]
    pub budget_duration: Option<String>,
    /// When `spend` next resets
    pub budget_reset_at: Option<DateTime<Utc>>,
    pub rpm_limit: Option<i32>,
    pub tpm_limit: Option<i32>,
    pub blocked: bool,
    pub created_at: DateTime<Utc>,
    /// Guardrails on every request from the team's keys (names)
    pub guardrails: Vec<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct NewTeam {
    pub name: String,
    pub models: Option<Vec<String>>,
    pub max_budget: Option<f64>,
    /// Reset `spend` every period: `30d`, `7d`, `24h`, `1mo`… `""` = never
    pub budget_duration: Option<String>,
    pub rpm_limit: Option<i32>,
    pub tpm_limit: Option<i32>,
    /// Guardrail names
    pub guardrails: Option<Vec<String>>,
}

#[derive(Deserialize, ToSchema)]
pub struct UpdateTeam {
    pub name: Option<String>,
    pub models: Option<Vec<String>>,
    pub max_budget: Option<f64>,
    /// Reset `spend` every period: `30d`, `7d`, `24h`, `1mo`… `""` = never
    pub budget_duration: Option<String>,
    pub rpm_limit: Option<i32>,
    pub tpm_limit: Option<i32>,
    pub blocked: Option<bool>,
    /// Guardrail names; replaces the list
    pub guardrails: Option<Vec<String>>,
}

#[derive(sqlx::FromRow, Serialize, ToSchema)]
pub struct TeamMember {
    pub user_id: i32,
    pub name: String,
    pub email: String,
    pub role: TeamRole,
    /// The member's own spend and cap (a user budget applies across all their teams and keys)
    pub max_budget: Option<f64>,
    pub spend: f64,
    pub budget_reset_at: Option<DateTime<Utc>>,
}

#[derive(Deserialize, ToSchema)]
pub struct AddMember {
    pub user_id: i32,
    /// Defaults to `member`
    pub role: Option<TeamRole>,
}

// ---------- keys ----------

#[derive(sqlx::FromRow, Serialize, ToSchema)]
pub struct ApiKey {
    pub id: i64,
    pub name: String,
    #[schema(example = "sk-ullm-ab12")]
    pub key_prefix: String,
    pub user_id: Option<i32>,
    pub team_id: Option<i64>,
    pub models: Vec<String>,
    pub max_budget: Option<f64>,
    pub spend: f64,
    /// How often `spend` resets to 0, e.g. `30 days`; null = never (lifetime budget)
    #[schema(example = "30 days")]
    pub budget_duration: Option<String>,
    /// When `spend` next resets
    pub budget_reset_at: Option<DateTime<Utc>>,
    pub rpm_limit: Option<i32>,
    pub tpm_limit: Option<i32>,
    pub expires_at: Option<DateTime<Utc>>,
    pub blocked: bool,
    pub last_used_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    /// After a regenerate with a grace period: when the old secret stops working
    pub previous_key_expires_at: Option<DateTime<Utc>>,
    /// Requests this key may have in progress at once; null = no limit
    pub max_parallel_requests: Option<i32>,
    /// Budgets in USD per model, e.g. `{"openai/gpt-4o": 5}`; they reset with the key's budget
    #[schema(value_type = HashMap<String, f64>)]
    pub model_max_budget: Json<HashMap<String, f64>>,
    /// Spend per model this budget period
    #[schema(value_type = HashMap<String, f64>)]
    pub model_spend: Json<HashMap<String, f64>>,
    /// Guardrails on every request with this key (names), besides its team's
    pub guardrails: Vec<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct NewApiKey {
    pub name: String,
    pub team_id: Option<i64>,
    /// Owner other than yourself (admins, or team admins for teammates)
    pub user_id: Option<i32>,
    /// Team key with no user: survives people leaving (needs `team_id`)
    #[serde(default)]
    pub service_account: bool,
    /// Allowed models; empty = whatever the team allows. Supports `openai/*`
    pub models: Option<Vec<String>>,
    pub max_budget: Option<f64>,
    /// Reset `spend` every period: `30d`, `7d`, `24h`, `1mo`… `""` = never
    pub budget_duration: Option<String>,
    pub rpm_limit: Option<i32>,
    pub tpm_limit: Option<i32>,
    /// 1 to 3650; omit for no expiry
    pub expires_in_days: Option<i64>,
    /// Requests this key may have in progress at once (at least 1); omit for no limit
    pub max_parallel_requests: Option<i32>,
    /// Budgets in USD per model, e.g. `{"openai/gpt-4o": 5}`, reset with the key's budget
    pub model_max_budget: Option<HashMap<String, f64>>,
    /// Guardrail names (admins only)
    pub guardrails: Option<Vec<String>>,
}

#[derive(Deserialize, ToSchema)]
pub struct UpdateApiKey {
    pub name: Option<String>,
    pub models: Option<Vec<String>>,
    pub max_budget: Option<f64>,
    /// Reset `spend` every period: `30d`, `7d`, `24h`, `1mo`… `""` = never
    pub budget_duration: Option<String>,
    pub rpm_limit: Option<i32>,
    pub tpm_limit: Option<i32>,
    /// Requests this key may have in progress at once (at least 1)
    pub max_parallel_requests: Option<i32>,
    /// Replaces all per-model budgets; `{}` removes them
    pub model_max_budget: Option<HashMap<String, f64>>,
    /// Guardrail names; replaces the list (admins only)
    pub guardrails: Option<Vec<String>>,
}

#[derive(Deserialize, ToSchema)]
pub struct RegenerateApiKey {
    /// Hours the old secret keeps working (0–168); 0 or absent = it stops at once
    pub grace_hours: Option<i32>,
}

#[derive(Serialize, ToSchema)]
pub struct CreatedApiKey {
    /// The full key. Returned only here, once: the server keeps just its hash.
    pub key: String,
    pub api_key: ApiKey,
}

// ---------- guardrails ----------

/// A check on requests before they reach a provider. It applies to every request when
/// `default_on`, otherwise to keys and teams that list it and requests that ask for it.
#[derive(sqlx::FromRow, Serialize, ToSchema)]
pub struct Guardrail {
    pub id: i64,
    #[schema(example = "mask-pii")]
    pub name: String,
    #[schema(value_type = GuardrailConfig)]
    pub config: Json<GuardrailConfig>,
    pub default_on: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Deserialize, ToSchema)]
pub struct NewGuardrail {
    /// Letters, digits, `-`, `_` and `.`; it can't be changed later
    #[schema(example = "mask-pii")]
    pub name: String,
    pub config: GuardrailConfig,
    /// Defaults to false
    pub default_on: Option<bool>,
}

/// Fields to change; omitted fields stay as they are
#[derive(Deserialize, ToSchema)]
pub struct UpdateGuardrail {
    pub config: Option<GuardrailConfig>,
    pub default_on: Option<bool>,
}

// ---------- providers ----------

/// The API key is stored encrypted; only its last 4 characters are ever returned.
#[derive(sqlx::FromRow, Serialize, ToSchema)]
pub struct Provider {
    pub id: i64,
    pub name: String,
    pub kind: ProviderKind,
    #[schema(example = "https://api.openai.com/v1")]
    pub base_url: String,
    /// `null` = no key (local servers)
    #[schema(example = "x7Qa")]
    pub api_key_last4: Option<String>,
    pub enabled: bool,
    /// Result of the last Test: `true` healthy, `false` failing, `null` never tested
    pub last_test_ok: Option<bool>,
    pub last_tested_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Deserialize, ToSchema)]
pub struct NewProvider {
    #[schema(example = "openai")]
    pub name: String,
    pub kind: ProviderKind,
    /// Up to the version, e.g. `https://api.openai.com/v1` or `https://api.anthropic.com/v1`
    pub base_url: String,
    /// Omit for servers that take no key
    pub api_key: Option<String>,
    /// Defaults to true
    pub enabled: Option<bool>,
}

/// Fields to change; omitted fields stay as they are
#[derive(Deserialize, ToSchema)]
pub struct UpdateProvider {
    pub name: Option<String>,
    pub kind: Option<ProviderKind>,
    pub base_url: Option<String>,
    /// A new key replaces the old one; `""` removes it
    pub api_key: Option<String>,
    pub enabled: Option<bool>,
}

// ---------- model catalog ----------

/// A model callers can use. `name` is what goes in a request's `model` and in allowlists.
/// The providers that serve it are its deployments (see `Deployment`).
#[derive(sqlx::FromRow, Serialize, ToSchema)]
pub struct LlmModel {
    pub id: i64,
    #[schema(example = "openai/gpt-4o-mini")]
    pub name: String,
    /// Other model names to try, in order, when this one fails
    pub fallbacks: Vec<String>,
    /// USD per 1M input tokens
    pub input_cost_per_mtok: Option<f64>,
    /// USD per 1M output tokens
    pub output_cost_per_mtok: Option<f64>,
    pub enabled: bool,
    pub created_at: DateTime<Utc>,
}

/// Creates the model and its first deployment (one provider) in one step.
#[derive(Deserialize, ToSchema)]
pub struct NewLlmModel {
    pub name: String,
    pub provider_id: i64,
    pub upstream_model: String,
    pub fallbacks: Option<Vec<String>>,
    pub input_cost_per_mtok: Option<f64>,
    pub output_cost_per_mtok: Option<f64>,
    /// Defaults to true
    pub enabled: Option<bool>,
}

/// Fields to change; omitted fields stay as they are. Provider/upstream are per-deployment now.
#[derive(Deserialize, ToSchema)]
pub struct UpdateLlmModel {
    pub fallbacks: Option<Vec<String>>,
    pub input_cost_per_mtok: Option<f64>,
    pub output_cost_per_mtok: Option<f64>,
    pub enabled: Option<bool>,
}

/// One backend serving a model: a provider + its own name for the model, with a traffic weight.
#[derive(sqlx::FromRow, Serialize, ToSchema)]
pub struct Deployment {
    pub id: i64,
    pub model_id: i64,
    pub provider_id: i64,
    #[schema(example = "gpt-4o-mini")]
    pub upstream_model: String,
    /// Relative share of traffic in the weighted-random pick
    pub weight: i32,
    pub enabled: bool,
    /// Benched until this time after a failure; null = available
    pub cooldown_until: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Deserialize, ToSchema)]
pub struct NewDeployment {
    pub provider_id: i64,
    pub upstream_model: String,
    /// Defaults to 1
    pub weight: Option<i32>,
    /// Defaults to true
    pub enabled: Option<bool>,
}

/// Fields to change; omitted fields stay as they are
#[derive(Deserialize, ToSchema)]
pub struct UpdateDeployment {
    pub provider_id: Option<i64>,
    pub upstream_model: Option<String>,
    pub weight: Option<i32>,
    pub enabled: Option<bool>,
}
