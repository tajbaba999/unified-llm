pub mod password;
pub mod principal;
pub mod session;
pub mod sso;

use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};

use redis::aio::ConnectionManager;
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
    let email = env_or("ADMIN_EMAIL", "admin@example.com");
    let pw = env_or("ADMIN_PASSWORD", "admin");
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

/// Env var's value, or `default` when unset or blank. docker compose turns an unset `${VAR}`
/// into "", so without the blank check an empty ADMIN_PASSWORD would wipe the admin password.
fn env_or(name: &str, default: &str) -> String {
    or_default(std::env::var(name).ok(), default)
}

fn or_default(value: Option<String>, default: &str) -> String {
    value
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| default.to_string())
}

#[cfg(test)]
mod admin_env_tests {
    use super::or_default;

    #[test]
    fn blank_or_missing_falls_back_to_the_default() {
        assert_eq!(or_default(None, "admin"), "admin");
        assert_eq!(or_default(Some(String::new()), "admin"), "admin");
        assert_eq!(or_default(Some("   ".into()), "admin"), "admin");
        assert_eq!(or_default(Some("secret".into()), "admin"), "secret");
    }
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
/// Shared through Redis when configured; per process without it, or while it's down.
#[derive(Default)]
pub struct LoginLimiter {
    redis: Option<ConnectionManager>,
    failures: Mutex<HashMap<String, (Instant, u32)>>,
}

impl LoginLimiter {
    pub fn new(redis: Option<ConnectionManager>) -> Self {
        Self {
            redis,
            failures: Mutex::default(),
        }
    }

    pub async fn check(&self, email: &str) -> AppResult<()> {
        let failures = match self.redis_failures(email).await {
            Some(count) => count,
            None => self.memory_failures(email),
        };
        if failures >= MAX_FAILURES {
            return Err(AppError::TooManyRequests(
                "Too many failed sign-ins. Try again in 15 minutes".into(),
            ));
        }
        Ok(())
    }

    pub async fn failed(&self, email: &str) {
        if let Some(mut redis) = self.redis.clone() {
            let key = redis_key(email);
            // The first failure starts the 15 minutes; later ones only add to the count
            let result: redis::RedisResult<()> = redis::pipe()
                .atomic()
                .cmd("SET")
                .arg(&key)
                .arg(0)
                .arg("EX")
                .arg(LOCKOUT.as_secs())
                .arg("NX")
                .ignore()
                .cmd("INCR")
                .arg(&key)
                .ignore()
                .query_async(&mut redis)
                .await;
            match result {
                Ok(()) => return,
                Err(e) => {
                    tracing::warn!("Redis login lockout failed, counting in this process: {e}")
                }
            }
        }
        self.lock()
            .entry(email.to_string())
            .or_insert((Instant::now(), 0))
            .1 += 1;
    }

    pub async fn succeeded(&self, email: &str) {
        if let Some(mut redis) = self.redis.clone() {
            let result: redis::RedisResult<()> = redis::cmd("DEL")
                .arg(redis_key(email))
                .query_async(&mut redis)
                .await;
            if let Err(e) = result {
                tracing::warn!("Redis login lockout reset failed: {e}");
            }
        }
        self.lock().remove(email);
    }

    /// `None` without Redis, or when it can't be reached
    async fn redis_failures(&self, email: &str) -> Option<u32> {
        let mut redis = self.redis.clone()?;
        match redis::cmd("GET")
            .arg(redis_key(email))
            .query_async::<Option<u32>>(&mut redis)
            .await
        {
            Ok(count) => Some(count.unwrap_or(0)),
            Err(e) => {
                tracing::warn!("Redis login lockout check failed, using this process: {e}");
                None
            }
        }
    }

    fn memory_failures(&self, email: &str) -> u32 {
        let mut failures = self.lock();
        match failures.get(email).copied() {
            Some((since, _)) if since.elapsed() >= LOCKOUT => {
                failures.remove(email);
                0
            }
            Some((_, count)) => count,
            None => 0,
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, (Instant, u32)>> {
        self.failures.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn redis_key(email: &str) -> String {
    format!("ullm:login:{email}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `a` checks while `b` records; with Redis they stand in for two API instances.
    async fn lockout_flow(a: &LoginLimiter, b: &LoginLimiter, email: &str) {
        for _ in 0..MAX_FAILURES {
            assert!(a.check(email).await.is_ok());
            b.failed(email).await;
        }
        assert!(
            a.check(email).await.is_err(),
            "locked after {MAX_FAILURES} failures"
        );
        b.succeeded(email).await;
        assert!(
            a.check(email).await.is_ok(),
            "a successful sign-in clears it"
        );
    }

    #[tokio::test]
    async fn locks_after_max_failures_in_memory() {
        let l = LoginLimiter::default();
        lockout_flow(&l, &l, "someone@example.com").await;
    }

    /// Runs only when `REDIS_URL` is set (e.g. `REDIS_URL=redis://localhost:6379 cargo test`).
    #[tokio::test]
    async fn redis_lockout_is_shared_and_expires() {
        let Some(mut redis) = ullm_gateway::redis_from_env().await else {
            return;
        };
        let (a, b) = (
            LoginLimiter::new(Some(redis.clone())),
            LoginLimiter::new(Some(redis.clone())),
        );
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let email = format!("lockout-{nanos}@example.com");
        lockout_flow(&a, &b, &email).await;

        // A key without a TTL would lock the email forever
        b.failed(&email).await;
        b.failed(&email).await;
        let ttl: i64 = redis::cmd("TTL")
            .arg(redis_key(&email))
            .query_async(&mut redis)
            .await
            .unwrap();
        assert!(
            (1..=LOCKOUT.as_secs() as i64).contains(&ttl),
            "ttl was {ttl}"
        );
        b.succeeded(&email).await;
    }
}
