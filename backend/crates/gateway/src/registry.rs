//! A model's provider and decrypted key, read on every request so changes apply right away.

use sqlx::PgPool;
use ullm_core::{crypto::SecretBox, llm::ProviderKind};

use crate::error::LlmError;

pub struct Deployment {
    /// Our name, e.g. `openai/gpt-4o-mini`
    pub model: String,
    pub provider: String,
    pub kind: ProviderKind,
    pub base_url: String,
    /// Decrypted; `None` for providers that take no key (local servers)
    pub api_key: Option<String>,
    /// The provider's own name for the model, e.g. `gpt-4o-mini`
    pub upstream_model: String,
    pub fallbacks: Vec<String>,
    /// USD per 1M input/output tokens, for spend tracking; `None` = free/unpriced
    pub input_cost_per_mtok: Option<f64>,
    pub output_cost_per_mtok: Option<f64>,
}

#[derive(sqlx::FromRow)]
struct Row {
    model: String,
    provider: String,
    kind: ProviderKind,
    base_url: String,
    api_key_encrypted: Option<String>,
    upstream_model: String,
    fallbacks: Vec<String>,
    input_cost_per_mtok: Option<f64>,
    output_cost_per_mtok: Option<f64>,
}

/// `None` when the model doesn't exist, or it or its provider is disabled.
pub async fn find(
    db: &PgPool,
    secrets: &SecretBox,
    name: &str,
) -> Result<Option<Deployment>, LlmError> {
    let row: Option<Row> = sqlx::query_as(
        "SELECT m.name AS model, p.name AS provider, p.kind, p.base_url, p.api_key_encrypted,
                m.upstream_model, m.fallbacks, m.input_cost_per_mtok, m.output_cost_per_mtok
         FROM models m JOIN providers p ON p.id = m.provider_id
         WHERE m.name = $1 AND m.enabled AND p.enabled",
    )
    .bind(name)
    .fetch_optional(db)
    .await
    .map_err(LlmError::internal)?;
    let Some(r) = row else { return Ok(None) };

    let api_key = match &r.api_key_encrypted {
        None => None,
        Some(sealed) => Some(secrets.decrypt(sealed).ok_or_else(|| {
            LlmError::internal(format!(
                "provider {}: its API key can't be decrypted (was ULLM_ENCRYPTION_KEY changed?)",
                r.provider
            ))
        })?),
    };
    Ok(Some(Deployment {
        model: r.model,
        provider: r.provider,
        kind: r.kind,
        base_url: r.base_url,
        api_key,
        upstream_model: r.upstream_model,
        fallbacks: r.fallbacks,
        input_cost_per_mtok: r.input_cost_per_mtok,
        output_cost_per_mtok: r.output_cost_per_mtok,
    }))
}
