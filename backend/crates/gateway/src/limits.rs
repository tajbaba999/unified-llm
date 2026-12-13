//! Requests- and tokens-per-minute limits per key and per team, and each key's cap on
//! requests in progress at once (`max_parallel_requests`).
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
/// A request still counted as in progress after this long is assumed lost (its instance
/// crashed), so it can't hold one of its key's parallel slots forever
const IN_FLIGHT_STALE_SECS: u64 = 15 * 60;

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
type InFlightCounts = Arc<Mutex<HashMap<i64, u64>>>;

#[derive(Default)]
pub struct RateLimiter {
    redis: Option<ConnectionManager>,
    /// Used without Redis, and as the fallback while it's down
    memory: Windows,
    in_flight: InFlightCounts,
}

/// One request's slot under its key's `max_parallel_requests`. Dropping it frees the slot,
/// so it's held for as long as the response (including a stream) is being sent.
pub enum InFlight {
    Redis {
        redis: ConnectionManager,
        key: String,
        member: String,
    },
    Memory {
        counts: InFlightCounts,
        key_id: i64,
    },
}

impl Drop for InFlight {
    fn drop(&mut self) {
        match self {
            InFlight::Redis { redis, key, member } => {
                let (mut redis, key, member) =
                    (redis.clone(), std::mem::take(key), std::mem::take(member));
                tokio::spawn(async move {
                    let result: redis::RedisResult<()> = redis::cmd("ZREM")
                        .arg(&key)
                        .arg(&member)
                        .query_async(&mut redis)
                        .await;
                    if let Err(e) = result {
                        tracing::warn!("Freeing a parallel-request slot failed (it expires): {e}");
                    }
                });
            }
            InFlight::Memory { counts, key_id } => {
                let mut counts = counts.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(n) = counts.get_mut(key_id) {
                    *n -= 1;
                    if *n == 0 {
                        counts.remove(key_id);
                    }
                }
            }
        }
    }
}

impl RateLimiter {
    pub fn new(redis: Option<ConnectionManager>) -> Self {
        Self {
            redis,
            ..Self::default()
        }
    }

    /// Before a request: take one of the key's parallel-request slots, or fail if they're all
    /// in use. `None` when the key has no such limit.
    pub async fn start(&self, key_id: i64, max: Option<i32>) -> Result<Option<InFlight>, LlmError> {
        let Some(max) = max else {
            return Ok(None);
        };
        let (slot, running) = match self.redis.clone() {
            Some(redis) => match redis_start(redis.clone(), key_id).await {
                Ok((key, member, running)) => (InFlight::Redis { redis, key, member }, running),
                Err(e) => {
                    tracing::warn!(
                        "Redis parallel-request count failed, counting in this process: {e}"
                    );
                    self.memory_start(key_id)
                }
            },
            None => self.memory_start(key_id),
        };
        // `running` includes this request; returning the error drops `slot`, freeing it
        if running > u64::try_from(max).unwrap_or(0) {
            return Err(LlmError::rate_limited(format!(
                "This key's limit of {max} requests in progress at once is reached"
            )));
        }
        Ok(Some(slot))
    }

    fn memory_start(&self, key_id: i64) -> (InFlight, u64) {
        let mut counts = self.in_flight.lock().unwrap_or_else(|e| e.into_inner());
        let n = counts.entry(key_id).or_insert(0);
        *n += 1;
        let slot = InFlight::Memory {
            counts: self.in_flight.clone(),
            key_id,
        };
        (slot, *n)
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

fn unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// One sorted set per key: a random member per request in progress, scored by its start
/// time, so stale ones can be dropped. Returns (set, this request's member, count incl. it).
async fn redis_start(
    mut redis: ConnectionManager,
    key_id: i64,
) -> redis::RedisResult<(String, String, u64)> {
    let key = format!("ullm:inflight:{key_id}");
    let member = ullm_core::tokens::random_token();
    let now = unix_secs();
    let (running,): (u64,) = redis::pipe()
        .atomic()
        .zrembyscore(&key, "-inf", now - IN_FLIGHT_STALE_SECS)
        .ignore()
        .zadd(&key, &member, now)
        .ignore()
        .zcard(&key)
        .expire(&key, IN_FLIGHT_STALE_SECS as i64)
        .ignore()
        .query_async(&mut redis)
        .await?;
    Ok((key, member, running))
}

/// One hash per bucket per clock minute: `req` and `tok` counters
fn window_key(bucket: &str) -> String {
    let minute = unix_secs() / 60;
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

    #[tokio::test]
    async fn caps_requests_in_progress() {
        let l = RateLimiter::default();
        assert!(
            l.start(1, None).await.unwrap().is_none(),
            "no limit, no slot"
        );
        let a = l.start(1, Some(2)).await.unwrap();
        let _b = l.start(1, Some(2)).await.unwrap();
        assert!(l.start(1, Some(2)).await.is_err(), "both slots in use");
        assert!(l.start(2, Some(2)).await.is_ok(), "other keys are separate");
        drop(a);
        assert!(
            l.start(1, Some(2)).await.is_ok(),
            "a finished, freeing its slot"
        );
    }

    /// Runs only when `REDIS_URL` is set, like the test below.
    #[tokio::test]
    async fn redis_in_flight_is_shared_across_instances() {
        let Some(redis) = redis_from_env().await else {
            return;
        };
        let (a, b) = (
            RateLimiter::new(Some(redis.clone())),
            RateLimiter::new(Some(redis)),
        );
        // Negative, so unused by real keys; unique per run, since a test's last slots stay in
        // Redis (their release is spawned and the test ends first) until they go stale
        let key_id = -(SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos() as i64);
        let first = a.start(key_id, Some(2)).await.unwrap();
        let _second = b.start(key_id, Some(2)).await.unwrap();
        assert!(
            a.start(key_id, Some(2)).await.is_err(),
            "b's request counts for a"
        );
        drop(first); // freed from a spawned task
        for _ in 0..50 {
            if b.start(key_id, Some(2)).await.is_ok() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("b never saw a's slot freed");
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
