//! Resolves a model name to the deployments that can serve it, read on every request so
//! changes apply right away. The gateway picks one deployment (weighted random) and benches
//! failing ones with a cooldown.

use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use sqlx::PgPool;
use ullm_core::{crypto::SecretBox, llm::ProviderKind};

use crate::error::LlmError;

/// One backend that can serve a model: a provider plus its own name for the model.
#[derive(Clone)]
pub struct Deployment {
    pub deployment_id: i64,
    /// Our public name, e.g. `openai/gpt-4o-mini`
    pub model: String,
    pub provider: String,
    pub kind: ProviderKind,
    pub base_url: String,
    /// Decrypted; `None` for providers that take no key (local servers)
    pub api_key: Option<String>,
    /// The provider's own name for the model, e.g. `gpt-4o-mini`
    pub upstream_model: String,
    /// Relative share of traffic in the weighted-random pick
    pub weight: i32,
    /// USD per 1M input/output tokens, for spend tracking; `None` = free/unpriced
    pub input_cost_per_mtok: Option<f64>,
    pub output_cost_per_mtok: Option<f64>,
}

/// A catalog model and the deployments currently available to serve it (enabled, not cooled down).
pub struct Resolved {
    pub fallbacks: Vec<String>,
    pub deployments: Vec<Deployment>,
}

#[derive(sqlx::FromRow)]
struct ModelRow {
    fallbacks: Vec<String>,
}

#[derive(sqlx::FromRow)]
struct Row {
    deployment_id: i64,
    model: String,
    provider: String,
    kind: ProviderKind,
    base_url: String,
    api_key_encrypted: Option<String>,
    upstream_model: String,
    weight: i32,
    input_cost_per_mtok: Option<f64>,
    output_cost_per_mtok: Option<f64>,
}

/// Whether the model exists and is enabled, without loading its deployments
pub async fn is_enabled(db: &PgPool, name: &str) -> Result<bool, LlmError> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM models WHERE name = $1 AND enabled)")
        .bind(name)
        .fetch_one(db)
        .await
        .map_err(LlmError::internal)
}

/// `None` when the model doesn't exist or is disabled. `deployments` may be empty when every
/// deployment is disabled or cooling down — the caller then moves on to the model's fallbacks.
pub async fn find(
    db: &PgPool,
    secrets: &SecretBox,
    name: &str,
) -> Result<Option<Resolved>, LlmError> {
    let model: Option<ModelRow> =
        sqlx::query_as("SELECT fallbacks FROM models WHERE name = $1 AND enabled")
            .bind(name)
            .fetch_optional(db)
            .await
            .map_err(LlmError::internal)?;
    let Some(model) = model else { return Ok(None) };

    let rows: Vec<Row> = sqlx::query_as(
        "SELECT d.id AS deployment_id, m.name AS model, p.name AS provider, p.kind,
                p.base_url, p.api_key_encrypted, d.upstream_model, d.weight,
                m.input_cost_per_mtok, m.output_cost_per_mtok
         FROM model_deployments d
         JOIN models m ON m.id = d.model_id
         JOIN providers p ON p.id = d.provider_id
         WHERE m.name = $1 AND d.enabled AND p.enabled
               AND (d.cooldown_until IS NULL OR d.cooldown_until < now())
         ORDER BY d.id",
    )
    .bind(name)
    .fetch_all(db)
    .await
    .map_err(LlmError::internal)?;
    Ok(Some(Resolved {
        fallbacks: model.fallbacks,
        deployments: unseal(secrets, rows)?,
    }))
}

/// Every model on provider `id`, once per upstream name, enabled or not: for its connection test
pub async fn on_provider(
    db: &PgPool,
    secrets: &SecretBox,
    id: i64,
) -> Result<Vec<Deployment>, LlmError> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT DISTINCT ON (d.upstream_model) d.id AS deployment_id, m.name AS model,
                p.name AS provider, p.kind, p.base_url, p.api_key_encrypted, d.upstream_model,
                d.weight, m.input_cost_per_mtok, m.output_cost_per_mtok
         FROM model_deployments d
         JOIN models m ON m.id = d.model_id
         JOIN providers p ON p.id = d.provider_id
         WHERE p.id = $1
         ORDER BY d.upstream_model, d.id",
    )
    .bind(id)
    .fetch_all(db)
    .await
    .map_err(LlmError::internal)?;
    unseal(secrets, rows)
}

/// Rows with their provider's key decrypted
fn unseal(secrets: &SecretBox, rows: Vec<Row>) -> Result<Vec<Deployment>, LlmError> {
    let mut deployments = Vec::with_capacity(rows.len());
    for r in rows {
        let api_key = match &r.api_key_encrypted {
            None => None,
            Some(sealed) => Some(secrets.decrypt(sealed).ok_or_else(|| {
                LlmError::internal(format!(
                    "provider {}: its API key can't be decrypted (was ULLM_ENCRYPTION_KEY changed?)",
                    r.provider
                ))
            })?),
        };
        deployments.push(Deployment {
            deployment_id: r.deployment_id,
            model: r.model,
            provider: r.provider,
            kind: r.kind,
            base_url: r.base_url,
            api_key,
            upstream_model: r.upstream_model,
            weight: r.weight,
            input_cost_per_mtok: r.input_cost_per_mtok,
            output_cost_per_mtok: r.output_cost_per_mtok,
        });
    }
    Ok(deployments)
}

/// Order the deployments to try: a weight-biased random primary first, then the rest. The
/// weighting that balances load is the primary pick; fallthrough order doesn't affect balance.
pub fn order(deployments: &[Deployment]) -> Vec<&Deployment> {
    if deployments.len() <= 1 {
        return deployments.iter().collect();
    }
    let total: i64 = deployments.iter().map(|d| d.weight.max(0) as i64).sum();
    let primary = if total <= 0 {
        0
    } else {
        let mut r = (next_rand() % total as u64) as i64;
        deployments
            .iter()
            .position(|d| {
                r -= d.weight.max(0) as i64;
                r < 0
            })
            .unwrap_or(0)
    };
    let mut out = Vec::with_capacity(deployments.len());
    out.push(&deployments[primary]);
    out.extend(
        deployments
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != primary)
            .map(|(_, d)| d),
    );
    out
}

/// Bench a deployment for `secs` after it fails, so `find` skips it until then. Fire-and-forget.
pub fn cooldown(db: PgPool, deployment_id: i64, secs: i64) {
    tokio::spawn(async move {
        let r = sqlx::query(
            "UPDATE model_deployments SET cooldown_until = now() + make_interval(secs => $2) WHERE id = $1",
        )
        .bind(deployment_id)
        .bind(secs as f64)
        .execute(&db)
        .await;
        if let Err(e) = r {
            tracing::warn!("cooling down deployment {deployment_id} failed: {e}");
        }
    });
}

/// Small non-crypto PRNG (xorshift64) so weighted selection needs no `rand` dependency.
/// Racy across threads on purpose — approximate load balancing doesn't need exactness.
fn next_rand() -> u64 {
    static STATE: AtomicU64 = AtomicU64::new(0);
    let mut x = STATE.load(Ordering::Relaxed);
    if x == 0 {
        x = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15)
            | 1;
    }
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    STATE.store(x, Ordering::Relaxed);
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dep(weight: i32) -> Deployment {
        Deployment {
            deployment_id: 0,
            model: "m".into(),
            provider: "p".into(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: String::new(),
            api_key: None,
            upstream_model: "m".into(),
            weight,
            input_cost_per_mtok: None,
            output_cost_per_mtok: None,
        }
    }

    #[test]
    fn order_returns_every_deployment_once() {
        let deps = vec![dep(1), dep(2), dep(0)];
        let ordered = order(&deps);
        assert_eq!(ordered.len(), 3, "all deployments are tried, none dropped");
    }

    #[test]
    fn weighting_biases_the_primary() {
        // One heavily weighted deployment should be the primary the large majority of the time.
        let deps = vec![dep(1), dep(99)];
        let mut heavy_first = 0;
        for _ in 0..1000 {
            if std::ptr::eq(order(&deps)[0], &deps[1]) {
                heavy_first += 1;
            }
        }
        assert!(
            heavy_first > 850,
            "weight 99 vs 1 should win most picks, got {heavy_first}/1000"
        );
    }
}
