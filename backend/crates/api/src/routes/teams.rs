use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde_json::json;
use sqlx::PgPool;
use ullm_core::{
    error::{AppError, AppResult},
    permissions::{Permission, TeamRole},
};

use crate::{
    audit,
    auth::{self, Principal},
    budget,
    models::{AddMember, NewTeam, Team, TeamMember, UpdateTeam},
    routes::guardrails,
};

const TEAM_COLS: &str = "t.id, t.name, t.models, t.max_budget, t.spend, t.budget_duration, \
                         t.budget_reset_at, t.rpm_limit, t.tpm_limit, t.blocked, t.created_at, \
                         t.guardrails";

/// Proxy admins, or the team's own team_admins
async fn require_team_manager(db: &PgPool, p: &Principal, team_id: i64) -> AppResult<()> {
    if p.has(Permission::TeamsWrite) || auth::is_team_admin(db, p, team_id).await? {
        Ok(())
    } else {
        Err(AppError::Forbidden)
    }
}

/// List teams: all of them with `teams:read`, otherwise the ones you're on
#[utoipa::path(get, path = "/api/v1/teams", tag = "teams", responses((status = 200, body = Vec<Team>)))]
pub async fn list_teams(State(db): State<PgPool>, p: Principal) -> AppResult<Json<Vec<Team>>> {
    let teams = if p.has(Permission::TeamsRead) {
        let sql = format!("SELECT {TEAM_COLS} FROM teams t ORDER BY t.name");
        sqlx::query_as::<_, Team>(&sql).fetch_all(&db).await?
    } else {
        let sql = format!(
            "SELECT {TEAM_COLS} FROM teams t JOIN team_members m ON m.team_id = t.id
             WHERE m.user_id = $1 ORDER BY t.name"
        );
        sqlx::query_as::<_, Team>(&sql)
            .bind(p.user_id)
            .fetch_all(&db)
            .await?
    };
    Ok(Json(teams))
}

/// Create a team
#[utoipa::path(post, path = "/api/v1/teams", tag = "teams", request_body = NewTeam,
    responses((status = 201, body = Team), (status = 409, description = "Name taken")))]
pub async fn create_team(
    State(db): State<PgPool>,
    p: Principal,
    Json(body): Json<NewTeam>,
) -> AppResult<(StatusCode, Json<Team>)> {
    p.require(Permission::TeamsWrite)?;
    let name = body.name.trim();
    if name.is_empty() {
        return Err(AppError::BadRequest("A team needs a name".into()));
    }
    let duration = budget::parse(body.budget_duration.as_deref())?;
    let team_guardrails = body.guardrails.unwrap_or_default();
    guardrails::check_names(&db, &team_guardrails).await?;
    let sql = format!(
        "INSERT INTO teams AS t (name, models, max_budget, rpm_limit, tpm_limit, budget_duration, budget_reset_at, guardrails)
         VALUES ($1, $2, $3, $4, $5, NULLIF($6, ''), now() + NULLIF($6, '')::interval, $7)
         RETURNING {TEAM_COLS}"
    );
    let team = sqlx::query_as::<_, Team>(&sql)
        .bind(name)
        .bind(body.models.unwrap_or_default())
        .bind(body.max_budget)
        .bind(body.rpm_limit)
        .bind(body.tpm_limit)
        .bind(duration)
        .bind(&team_guardrails)
        .fetch_one(&db)
        .await?;
    audit::record(
        &db,
        &p,
        "team.create",
        format!("team:{}", team.id),
        json!({ "name": name, "guardrails": team_guardrails }),
    )
    .await;
    Ok((StatusCode::CREATED, Json(team)))
}

/// Change a team's models, budget, limits or blocked state (proxy admins only)
#[utoipa::path(patch, path = "/api/v1/teams/{id}", tag = "teams", request_body = UpdateTeam,
    params(("id" = i64, Path)), responses((status = 200, body = Team)))]
pub async fn update_team(
    State(db): State<PgPool>,
    p: Principal,
    Path(id): Path<i64>,
    Json(body): Json<UpdateTeam>,
) -> AppResult<Json<Team>> {
    p.require(Permission::TeamsWrite)?;
    if let Some(names) = &body.guardrails {
        guardrails::check_names(&db, names).await?;
    }
    let duration = budget::parse(body.budget_duration.as_deref())?;
    let details = json!({ "models": body.models, "max_budget": body.max_budget,
                          "budget_duration": duration, "blocked": body.blocked,
                          "guardrails": body.guardrails });
    let sql = format!(
        "UPDATE teams AS t SET name = COALESCE($2, name), models = COALESCE($3, models),
             max_budget = COALESCE($4, max_budget), rpm_limit = COALESCE($5, rpm_limit),
             tpm_limit = COALESCE($6, tpm_limit), blocked = COALESCE($7, blocked),
             guardrails = COALESCE($9, guardrails),
             {}
         WHERE id = $1 RETURNING {TEAM_COLS}",
        budget::set_sql(8)
    );
    let team = sqlx::query_as::<_, Team>(&sql)
        .bind(id)
        .bind(body.name)
        .bind(body.models)
        .bind(body.max_budget)
        .bind(body.rpm_limit)
        .bind(body.tpm_limit)
        .bind(body.blocked)
        .bind(duration)
        .bind(&body.guardrails)
        .fetch_optional(&db)
        .await?
        .ok_or(AppError::NotFound)?;
    audit::record(&db, &p, "team.update", format!("team:{id}"), details).await;
    Ok(Json(team))
}

/// List a team's members
#[utoipa::path(get, path = "/api/v1/teams/{id}/members", tag = "teams",
    params(("id" = i64, Path)), responses((status = 200, body = Vec<TeamMember>)))]
pub async fn list_members(
    State(db): State<PgPool>,
    p: Principal,
    Path(id): Path<i64>,
) -> AppResult<Json<Vec<TeamMember>>> {
    if !p.has(Permission::TeamsRead) && auth::team_role(&db, &p, id).await?.is_none() {
        return Err(AppError::Forbidden);
    }
    let members = sqlx::query_as::<_, TeamMember>(
        "SELECT u.id AS user_id, u.name, u.email, m.role,
                u.max_budget, u.spend, u.budget_reset_at
         FROM team_members m JOIN users u ON u.id = m.user_id
         WHERE m.team_id = $1 ORDER BY u.name",
    )
    .bind(id)
    .fetch_all(&db)
    .await?;
    Ok(Json(members))
}

/// Add a member, or change their team role
#[utoipa::path(post, path = "/api/v1/teams/{id}/members", tag = "teams", request_body = AddMember,
    params(("id" = i64, Path)), responses((status = 204, description = "Added or updated")))]
pub async fn add_member(
    State(db): State<PgPool>,
    p: Principal,
    Path(id): Path<i64>,
    Json(body): Json<AddMember>,
) -> AppResult<StatusCode> {
    require_team_manager(&db, &p, id).await?;
    let role = body.role.unwrap_or(TeamRole::Member);
    sqlx::query(
        "INSERT INTO team_members (team_id, user_id, role) VALUES ($1, $2, $3)
         ON CONFLICT (team_id, user_id) DO UPDATE SET role = EXCLUDED.role",
    )
    .bind(id)
    .bind(body.user_id)
    .bind(role)
    .execute(&db)
    .await?;
    audit::record(
        &db,
        &p,
        "team.member_add",
        format!("team:{id}"),
        json!({ "user_id": body.user_id, "role": role }),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

/// Remove a member (their personal keys on this team stop working only if you also delete them)
#[utoipa::path(delete, path = "/api/v1/teams/{id}/members/{user_id}", tag = "teams",
    params(("id" = i64, Path), ("user_id" = i32, Path)), responses((status = 204, description = "Removed")))]
pub async fn remove_member(
    State(db): State<PgPool>,
    p: Principal,
    Path((id, user_id)): Path<(i64, i32)>,
) -> AppResult<StatusCode> {
    require_team_manager(&db, &p, id).await?;
    let removed = sqlx::query("DELETE FROM team_members WHERE team_id = $1 AND user_id = $2")
        .bind(id)
        .bind(user_id)
        .execute(&db)
        .await?
        .rows_affected();
    if removed == 0 {
        return Err(AppError::NotFound);
    }
    audit::record(
        &db,
        &p,
        "team.member_remove",
        format!("team:{id}"),
        json!({ "user_id": user_id }),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}
