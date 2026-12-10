//! Requests- and tokens-per-minute limits per key and per team. Kept in memory, so they
//! apply per server process: move them to Redis once you run more than one instance.
//!
//! Requests are counted up-front (in `check`); tokens are only known after the response,
//! so `add_tokens` records them and the next request's `check` sees the running total.
//! A single large request can overshoot the token limit once, then further requests in the
//! same minute are blocked — the same approximation LiteLLM uses.

use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use crate::error::LlmError;

const WINDOW: Duration = Duration::from_secs(60);

struct Counts {
    start: Instant,
    requests: u32,
    tokens: u64,
}

#[derive(Default)]
pub struct RateLimiter {
    windows: Mutex<HashMap<String, Counts>>,
}

impl RateLimiter {
    /// Before a request: reject if this minute's requests or tokens already hit a limit,
    /// otherwise count the request.
    pub fn check(
        &self,
        bucket: &str,
        rpm_limit: Option<i32>,
        tpm_limit: Option<i32>,
    ) -> Result<(), LlmError> {
        if rpm_limit.is_none() && tpm_limit.is_none() {
            return Ok(());
        }
        let now = Instant::now();
        let mut windows = self.windows.lock().unwrap_or_else(|e| e.into_inner());
        let c = windows.entry(bucket.to_string()).or_insert(Counts {
            start: now,
            requests: 0,
            tokens: 0,
        });
        if now.duration_since(c.start) >= WINDOW {
            c.start = now;
            c.requests = 0;
            c.tokens = 0;
        }
        let what = || bucket.split(':').next().unwrap_or("key").to_string();
        if let Some(limit) = rpm_limit
            && c.requests >= u32::try_from(limit).unwrap_or(0)
        {
            return Err(LlmError::rate_limited(format!(
                "This {}'s limit of {limit} requests per minute is reached",
                what()
            )));
        }
        if let Some(limit) = tpm_limit
            && c.tokens >= u64::try_from(limit).unwrap_or(0)
        {
            return Err(LlmError::rate_limited(format!(
                "This {}'s limit of {limit} tokens per minute is reached",
                what()
            )));
        }
        c.requests += 1;
        Ok(())
    }

    /// After a request: add the tokens it used to this minute's running total.
    pub fn add_tokens(&self, bucket: &str, tokens: u64) {
        if tokens == 0 {
            return;
        }
        let now = Instant::now();
        let mut windows = self.windows.lock().unwrap_or_else(|e| e.into_inner());
        let c = windows.entry(bucket.to_string()).or_insert(Counts {
            start: now,
            requests: 0,
            tokens: 0,
        });
        if now.duration_since(c.start) >= WINDOW {
            c.start = now;
            c.requests = 0;
            c.tokens = 0;
        }
        c.tokens = c.tokens.saturating_add(tokens);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_after_the_request_limit() {
        let l = RateLimiter::default();
        assert!(l.check("key:1", Some(2), None).is_ok());
        assert!(l.check("key:1", Some(2), None).is_ok());
        assert!(l.check("key:1", Some(2), None).is_err());
        assert!(l.check("key:2", Some(2), None).is_ok()); // separate bucket
        assert!(l.check("key:1", None, None).is_ok()); // no limit set
    }

    #[test]
    fn blocks_once_tokens_exceed_the_limit() {
        let l = RateLimiter::default();
        // Under the limit: allowed, then we learn it used 120 tokens
        assert!(l.check("key:9", None, Some(100)).is_ok());
        l.add_tokens("key:9", 120);
        // Now over 100 tokens this minute: the next request is blocked
        assert!(l.check("key:9", None, Some(100)).is_err());
    }
}
