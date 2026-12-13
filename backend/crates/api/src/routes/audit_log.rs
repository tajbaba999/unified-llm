use axum::{
    Json,
    extract::{Query, State},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::Value;
use sqlx::PgPool;
use ullm_core::{error::AppResult, permissions::Permission};
use utoipa::ToSchema;

use crate::auth::Principal;

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AuditQuery {
    /// Only entries older than this id: the previous page's `next_before`
    pub before: Option<i64>,
    /// Page size (1–200, default 50)
    pub limit: Option<i64>,
    /// Only one kind of action: key, team, user, model, deployment, provider or auth (sign-ins)
    pub kind: Option<String>,
}

/// One change. Names are looked up now, so they're null for anything since deleted.
#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct AuditEntry {
    pub id: i64,
    pub created_at: DateTime<Utc>,
    /// "user:<id>", "master_key", or "anonymous" for failed sign-ins
    pub actor: String,
    pub actor_email: Option<String>,
    /// e.g. "key.create", "team.member_add"
    pub action: String,
    /// e.g. "key:12", or "email:<address>" for a failed sign-in with no matching account
    pub target: String,
    pub target_name: Option<String>,
    /// The request's fields as recorded; null means the field wasn't sent
    #[serde(serialize_with = "as_json")]
    #[schema(value_type = Object)]
    pub details: String,
}

/// JSONB is read as text (sqlx's `json` feature is off) and sent as the JSON it is
fn as_json<S: Serializer>(text: &str, s: S) -> Result<S::Ok, S::Error> {
    serde_json::from_str::<Value>(text)
        .map_err(serde::ser::Error::custom)?
        .serialize(s)
}

#[derive(Serialize, ToSchema)]
pub struct AuditPage {
    pub items: Vec<AuditEntry>,
    /// Pass as `before` for the next page; null when there are no more
    pub next_before: Option<i64>,
}

/// Audit log, newest first: every change made through the admin API, and who made it.
#[utoipa::path(get, path = "/api/v1/audit", tag = "audit",
    params(AuditQuery),
    responses((status = 200, body = AuditPage), (status = 403, description = "Needs `audit:read`")))]
pub async fn list(
    State(db): State<PgPool>,
    p: Principal,
    Query(q): Query<AuditQuery>,
) -> AppResult<Json<AuditPage>> {
    p.require(Permission::AuditRead)?;
    let limit = q.limit.unwrap_or(50).clamp(1, 200);

    // One extra row tells whether there's a next page
    let mut items = sqlx::query_as::<_, AuditEntry>(
        "SELECT a.id, a.created_at, a.actor, a.action, a.target, a.details::text AS details,
                u.email AS actor_email,
                CASE t.kind
                    WHEN 'key' THEN (SELECT name FROM api_keys WHERE id = t.id)
                    WHEN 'team' THEN (SELECT name FROM teams WHERE id = t.id)
                    WHEN 'user' THEN (SELECT email FROM users WHERE id = t.id)
                    WHEN 'model' THEN (SELECT name FROM models WHERE id = t.id)
                    WHEN 'provider' THEN (SELECT name FROM providers WHERE id = t.id)
                    WHEN 'email' THEN substring(a.target FROM 7)
                    -- A deployment is named after its model
                    WHEN 'deployment' THEN
                        (SELECT name FROM models WHERE id = (a.details->>'model_id')::int8)
                END AS target_name
         FROM audit_log a
         CROSS JOIN LATERAL (SELECT split_part(a.target, ':', 1) AS kind,
                             substring(a.target FROM '^[a-z_]+:([0-9]+)$')::int8 AS id) t
         LEFT JOIN users u ON u.id = substring(a.actor FROM '^user:([0-9]+)')::int
         WHERE ($1::int8 IS NULL OR a.id < $1)
           AND ($2::text IS NULL OR split_part(a.action, '.', 1) = $2)
         ORDER BY a.id DESC
         LIMIT $3",
    )
    .bind(q.before)
    .bind(q.kind)
    .bind(limit + 1)
    .fetch_all(&db)
    .await?;

    let next_before = if items.len() as i64 > limit {
        items.truncate(limit as usize);
        items.last().map(|e| e.id)
    } else {
        None
    };
    Ok(Json(AuditPage { items, next_before }))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn details_go_out_as_json_not_a_string() {
        let entry = AuditEntry {
            id: 1,
            created_at: Utc::now(),
            actor: "master_key".into(),
            actor_email: None,
            action: "key.create".into(),
            target: "key:1".into(),
            target_name: None,
            details: r#"{"prefix":"sk-ab","team_id":null}"#.into(),
        };
        let out = serde_json::to_value(&entry).unwrap();
        assert_eq!(
            out["details"],
            json!({ "prefix": "sk-ab", "team_id": null })
        );
    }
}
