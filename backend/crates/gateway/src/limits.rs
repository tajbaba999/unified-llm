//! Requests- and tokens-per-minute limits per key and per team.
//!
//! With `REDIS_URL` set, the counts live in Redis so every API instance shares them; without
//! it (or while Redis is unreachable) they're kept in this process's memory.
//!
//! Requests are counted up-front (in `check`); tokens are only known after the response,
//! so `add_tokens` records them and the next request's `check` sees the running total.
//! A single large request can overshoot the token limit once, then further requests in the
//! same minute are blocked — the same approximation LiteLLM uses.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use redis::aio::{ConnectionManager, ConnectionManagerConfig};

use crate::error::LlmError;

const WINDOW: Duration = Duration::from_secs(60);
/// Redis keys outlive their minute a little, then expire on their own
const KEY_TTL: i64 = 120;

/// Connects to `REDIS_URL` if it's set. Panics if it's set but unreachable, like the database.
pub async fn redis_from_env() -> Option<ConnectionManager> {
    let url = std::env::var("REDIS_URL").ok().filter(|u| !u.is_empty())?;
    let client = redis::Client::open(url.as_str())
        .unwrap_or_else(|e| panic!("REDIS_URL is not a valid Redis URL: {e}"));
    // After a lost connection, calls wait on the reconnect. One quick attempt (not the default
    // ~6s of backoff) keeps requests from stalling during an outage: they fall back to memory.
    let config = ConnectionManagerConfig::new()
        .set_number_of_retries(0)
        .set_connection_timeout(Some(Duration::from_millis(250)))
        .set_response_timeout(Some(Duration::from_millis(250)));
    let conn = ConnectionManager::new_with_config(client, config)
        .await
        .unwrap_or_else(|e| panic!("Can't reach Redis at REDIS_URL: {e}"));
    tracing::info!("Rate limits and login lockouts are shared through Redis");
    Some(conn)
}

struct Counts {
    start: Instant,
    requests: u64,
    tokens: u64,
}

type Windows = Arc<Mutex<HashMap<String, Counts>>>;

#[derive(Default)]
pub struct RateLimiter {
    redis: Option<ConnectionManager>,
    /// Used without Redis, and as the fallback while it's down
    memory: Windows,
}

impl RateLimiter {
    pub fn new(redis: Option<ConnectionManager>) -> Self {
        Self {
            redis,
            memory: Windows::default(),
        }
    }

    /// Before a request: count it, and reject it if this minute's requests or tokens are
    /// over a limit.
    pub async fn check(
        &self,
        bucket: &str,
        rpm_limit: Option<i32>,
        tpm_limit: Option<i32>,
    ) -> Result<(), LlmError> {
        if rpm_limit.is_none() && tpm_limit.is_none() {
            return Ok(());
        }
        let (requests, tokens) = match self.redis.clone() {
            Some(redis) => match redis_count_request(redis, bucket).await {
                Ok(counts) => counts,
                Err(e) => {
                    tracing::warn!("Redis rate limit failed, counting in this process: {e}");
                    memory_count_request(&self.memory, bucket)
                }
            },
            None => memory_count_request(&self.memory, bucket),
        };

        let what = || bucket.split(':').next().unwrap_or("key").to_string();
        // `requests` includes this one
        if let Some(limit) = rpm_limit
            && requests > u64::try_from(limit).unwrap_or(0)
        {
            return Err(LlmError::rate_limited(format!(
                "This {}'s limit of {limit} requests per minute is reached",
                what()
            )));
        }
        if let Some(limit) = tpm_limit
            && tokens >= u64::try_from(limit).unwrap_or(0)
        {
            return Err(LlmError::rate_limited(format!(
                "This {}'s limit of {limit} tokens per minute is reached",
                what()
            )));
        }
        Ok(())
    }

    /// After a request: add the tokens it used to this minute's running total. Fire-and-forget,
    /// since it runs when a (possibly streamed) response finishes.
    pub fn add_tokens(&self, bucket: &str, tokens: u64) {
        if tokens == 0 {
            return;
        }
        let Some(mut redis) = self.redis.clone() else {
            return memory_add_tokens(&self.memory, bucket, tokens);
        };
        let (memory, bucket) = (self.memory.clone(), bucket.to_string());
        tokio::spawn(async move {
            let key = window_key(&bucket);
            let result: redis::RedisResult<()> = redis::pipe()
                .atomic()
                .hincr(&key, "tok", tokens)
                .ignore()
                .expire(&key, KEY_TTL)
                .ignore()
                .query_async(&mut redis)
                .await;
            if let Err(e) = result {
                tracing::warn!("Redis token count failed, counting in this process: {e}");
                memory_add_tokens(&memory, &bucket, tokens);
            }
        });
    }
}

/// One hash per bucket per clock minute: `req` and `tok` counters
fn window_key(bucket: &str) -> String {
    let minute = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        / 60;
    format!("ullm:rl:{bucket}:{minute}")
}

/// Atomically count a request and read the tokens so far: (requests incl. this one, tokens)
async fn redis_count_request(
    mut redis: ConnectionManager,
    bucket: &str,
) -> redis::RedisResult<(u64, u64)> {
    let key = window_key(bucket);
    let (requests, tokens): (u64, Option<u64>) = redis::pipe()
        .atomic()
        .hincr(&key, "req", 1)
        .hget(&key, "tok")
        .expire(&key, KEY_TTL)
        .ignore()
        .query_async(&mut redis)
        .await?;
    Ok((requests, tokens.unwrap_or(0)))
}

/// This bucket's counts for the current minute, starting a new minute when the last one ended
fn current<'a>(
    windows: &'a mut MutexGuard<'_, HashMap<String, Counts>>,
    bucket: &str,
) -> &'a mut Counts {
    let now = Instant::now();
    let c = windows.entry(bucket.to_string()).or_insert(Counts {
        start: now,
        requests: 0,
        tokens: 0,
    });
    if now.duration_since(c.start) >= WINDOW {
        *c = Counts {
            start: now,
            requests: 0,
            tokens: 0,
        };
    }
    c
}

fn memory_count_request(memory: &Windows, bucket: &str) -> (u64, u64) {
    let mut windows = memory.lock().unwrap_or_else(|e| e.into_inner());
    let c = current(&mut windows, bucket);
    c.requests += 1;
    (c.requests, c.tokens)
}

fn memory_add_tokens(memory: &Windows, bucket: &str, tokens: u64) {
    let mut windows = memory.lock().unwrap_or_else(|e| e.into_inner());
    let c = current(&mut windows, bucket);
    c.tokens = c.tokens.saturating_add(tokens);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn blocks_after_the_request_limit() {
        let l = RateLimiter::default();
        assert!(l.check("key:1", Some(2), None).await.is_ok());
        assert!(l.check("key:1", Some(2), None).await.is_ok());
        assert!(l.check("key:1", Some(2), None).await.is_err());
        assert!(l.check("key:2", Some(2), None).await.is_ok()); // separate bucket
        assert!(l.check("key:1", None, None).await.is_ok()); // no limit set
    }

    #[tokio::test]
    async fn blocks_once_tokens_exceed_the_limit() {
        let l = RateLimiter::default();
        // Under the limit: allowed, then we learn it used 120 tokens
        assert!(l.check("key:9", None, Some(100)).await.is_ok());
        l.add_tokens("key:9", 120);
        // Now over 100 tokens this minute: the next request is blocked
        assert!(l.check("key:9", None, Some(100)).await.is_err());
    }

    /// Two limiters on one Redis act like two API instances sharing counts.
    /// Runs only when `REDIS_URL` is set (e.g. `REDIS_URL=redis://localhost:6379 cargo test`).
    #[tokio::test]
    async fn redis_counts_are_shared_across_instances() {
        let Some(redis) = redis_from_env().await else {
            return;
        };
        let (a, b) = (
            RateLimiter::new(Some(redis.clone())),
            RateLimiter::new(Some(redis)),
        );
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();

        let rpm = format!("key:test-rpm-{nanos}");
        assert!(a.check(&rpm, Some(2), None).await.is_ok());
        assert!(b.check(&rpm, Some(2), None).await.is_ok());
        assert!(
            a.check(&rpm, Some(2), None).await.is_err(),
            "b's request counts for a"
        );

        let tpm = format!("key:test-tpm-{nanos}");
        assert!(a.check(&tpm, None, Some(100)).await.is_ok());
        b.add_tokens(&tpm, 120); // lands in Redis from a spawned task
        for _ in 0..50 {
            if a.check(&tpm, None, Some(100)).await.is_err() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("a never saw the tokens b recorded");
    }
}
