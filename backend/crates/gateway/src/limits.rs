//! Requests-per-minute limits per key and per team. Kept in memory, so they apply per
//! server process: move them to Redis once you run more than one instance.

use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use crate::error::LlmError;

const WINDOW: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct RateLimiter {
    windows: Mutex<HashMap<String, (Instant, u32)>>,
}

impl RateLimiter {
    pub fn hit(&self, bucket: &str, rpm_limit: Option<i32>) -> Result<(), LlmError> {
        let Some(limit) = rpm_limit else {
            return Ok(());
        };
        let limit = u32::try_from(limit).unwrap_or(0);
        let now = Instant::now();

        let mut windows = self.windows.lock().unwrap_or_else(|e| e.into_inner());
        let (start, count) = windows.entry(bucket.to_string()).or_insert((now, 0));
        if now.duration_since(*start) >= WINDOW {
            *start = now;
            *count = 0;
        }
        if *count >= limit {
            let what = bucket.split(':').next().unwrap_or("key");
            return Err(LlmError::rate_limited(format!(
                "This {what}'s limit of {limit} requests per minute is reached"
            )));
        }
        *count += 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_after_the_limit() {
        let l = RateLimiter::default();
        assert!(l.hit("key:1", Some(2)).is_ok());
        assert!(l.hit("key:1", Some(2)).is_ok());
        assert!(l.hit("key:1", Some(2)).is_err());
        assert!(l.hit("key:2", Some(2)).is_ok()); // separate bucket
        assert!(l.hit("key:1", None).is_ok()); // no limit set
    }
}
