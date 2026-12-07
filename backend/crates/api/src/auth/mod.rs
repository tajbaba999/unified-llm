pub mod password;
pub mod principal;
pub mod session;

use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};

use sqlx::PgPool;
use ullm_core::{
    error::{AppError, AppResult},
    permissions::TeamRole,
};

pub use principal::Principal;

/// When there is no active proxy_admin, create (or promote) `ADMIN_EMAIL` with `ADMIN_PASSWORD`.
pub async fn bootstrap_admin(db: &PgPool) {
    let admins: i64 =
        sqlx::query_scalar("SELECT count(*) FROM users WHERE is_active AND role = 'proxy_admin'")
            .fetch_one(db)
            .await
            .expect("Failed to count admins");
    if admins > 0 {
        return;
    }
    let (Ok(email), Ok(pw)) = (
        std::env::var("ADMIN_EMAIL"),
        std::env::var("ADMIN_PASSWORD"),
    ) else {
        tracing::warn!(
            "No active admin: set ADMIN_EMAIL and ADMIN_PASSWORD, or create one with ULLM_MASTER_KEY"
        );
        return;
    };
    let hash = password::hash(&pw).expect("ADMIN_PASSWORD needs at least 12 characters");
    sqlx::query(
        "INSERT INTO users (name, email, password_hash, role) VALUES ('Admin', $1, $2, 'proxy_admin')
         ON CONFLICT ((lower(email))) DO UPDATE
         SET role = 'proxy_admin', is_active = true, password_hash = EXCLUDED.password_hash",
    )
    .bind(email.trim())
    .bind(hash)
    .execute(db)
    .await
    .expect("Failed to create the admin");
    tracing::info!("Created admin {email}");
}

/// The caller's role in a team, if they're on it.
pub async fn team_role(db: &PgPool, p: &Principal, team_id: i64) -> AppResult<Option<TeamRole>> {
    let Some(user_id) = p.user_id else {
        return Ok(None);
    };
    Ok(
        sqlx::query_scalar("SELECT role FROM team_members WHERE team_id = $1 AND user_id = $2")
            .bind(team_id)
            .bind(user_id)
            .fetch_optional(db)
            .await?,
    )
}

pub async fn is_team_admin(db: &PgPool, p: &Principal, team_id: i64) -> AppResult<bool> {
    Ok(matches!(
        team_role(db, p, team_id).await?,
        Some(TeamRole::TeamAdmin)
    ))
}

const MAX_FAILURES: u32 = 5;
const LOCKOUT: Duration = Duration::from_secs(15 * 60);

/// Stops password guessing: 5 failed sign-ins per email locks it for 15 minutes.
#[derive(Default)]
pub struct LoginLimiter {
    failures: Mutex<HashMap<String, (Instant, u32)>>,
}

impl LoginLimiter {
    pub fn check(&self, email: &str) -> AppResult<()> {
        let mut failures = self.lock();
        if let Some((since, count)) = failures.get(email).copied() {
            if since.elapsed() >= LOCKOUT {
                failures.remove(email);
            } else if count >= MAX_FAILURES {
                return Err(AppError::TooManyRequests(
                    "Too many failed sign-ins. Try again in 15 minutes".into(),
                ));
            }
        }
        Ok(())
    }

    pub fn failed(&self, email: &str) {
        self.lock()
            .entry(email.to_string())
            .or_insert((Instant::now(), 0))
            .1 += 1;
    }

    pub fn succeeded(&self, email: &str) {
        self.lock().remove(email);
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, (Instant, u32)>> {
        self.failures.lock().unwrap_or_else(|e| e.into_inner())
    }
}
