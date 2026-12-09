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

/// Ensures the built-in admin login exists on every startup, in local and production.
/// Defaults to `admin@example.com` / `admin`; override with `ADMIN_EMAIL` / `ADMIN_PASSWORD`.
/// The password is (re)set to this value on every start, so the login always works.
pub async fn bootstrap_admin(db: &PgPool) {
    let email = std::env::var("ADMIN_EMAIL").unwrap_or_else(|_| "admin@example.com".into());
    let pw = std::env::var("ADMIN_PASSWORD").unwrap_or_else(|_| "admin".into());
    let email = email.trim();
    // hash_unchecked so the short, shared default `admin` is allowed here;
    // the 12-character rule still applies to real users and password changes.
    let hash = password::hash_unchecked(pw.trim()).expect("hashing the admin password");
    sqlx::query(
        "INSERT INTO users (name, email, password_hash, role) VALUES ('Admin', $1, $2, 'proxy_admin')
         ON CONFLICT ((lower(email))) DO UPDATE
         SET role = 'proxy_admin', is_active = true, password_hash = EXCLUDED.password_hash",
    )
    .bind(email)
    .bind(hash)
    .execute(db)
    .await
    .expect("Failed to create the admin");
    tracing::info!("Admin login ready: {email}");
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
