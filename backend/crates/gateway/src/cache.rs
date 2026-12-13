//! Exact-match response cache for non-streaming requests, in Redis. Off unless both
//! `REDIS_URL` and `LLM_CACHE_TTL_SECS` are set. Per request, a `cache` field steers it:
//! `{"no-cache": true}`, `{"no-store": true}`, `{"ttl": 600}`.

use axum::{
    body::Body,
    http::{HeaderValue, header},
    response::Response,
};
use bytes::Bytes;
use redis::aio::ConnectionManager;
use serde_json::Value;
use ullm_core::tokens::sha256_hex;

/// `hit` or `miss` on every response the cache handled, so callers can see which it was
pub const HEADER: &str = "x-ullm-cache";

pub struct Cache {
    redis: Option<ConnectionManager>,
    ttl_secs: u64,
}

/// What one request may do with the cache
#[derive(Debug, PartialEq)]
pub struct Control {
    pub read: bool,
    pub write: bool,
    pub ttl_secs: u64,
}

impl Cache {
    pub fn new(redis: Option<ConnectionManager>, ttl_secs: u64) -> Self {
        if ttl_secs > 0 && redis.is_none() {
            tracing::warn!(
                "LLM_CACHE_TTL_SECS is set but REDIS_URL isn't: response caching is off"
            );
        }
        Self { redis, ttl_secs }
    }

    /// Takes the `cache` field out of the request (providers reject unknown fields) and says
    /// what this request may do. `None` = caching is off, or the request streams.
    pub fn control(&self, req: &mut Value) -> Option<Control> {
        let asked = req.as_object_mut()?.remove("cache").unwrap_or_default();
        if self.redis.is_none() || self.ttl_secs == 0 || req["stream"].as_bool() == Some(true) {
            return None;
        }
        Some(parse_control(&asked, self.ttl_secs))
    }

    pub async fn get(&self, key: &str) -> Option<Bytes> {
        let mut redis = self.redis.clone()?;
        match redis::cmd("GET")
            .arg(key)
            .query_async::<Option<Vec<u8>>>(&mut redis)
            .await
        {
            Ok(hit) => hit.map(Bytes::from),
            Err(e) => {
                tracing::warn!("Cache lookup failed, calling the provider: {e}");
                None
            }
        }
    }

    /// Fire-and-forget: the caller already has its answer.
    pub fn put(&self, key: String, body: Bytes, ttl_secs: u64) {
        let Some(mut redis) = self.redis.clone() else {
            return;
        };
        tokio::spawn(async move {
            let result: redis::RedisResult<()> = redis::cmd("SET")
                .arg(&key)
                .arg(body.as_ref())
                .arg("EX")
                .arg(ttl_secs)
                .query_async(&mut redis)
                .await;
            if let Err(e) = result {
                tracing::warn!("Cache store failed: {e}");
            }
        });
    }
}

fn parse_control(asked: &Value, default_ttl: u64) -> Control {
    Control {
        read: asked["no-cache"].as_bool() != Some(true),
        write: asked["no-store"].as_bool() != Some(true),
        ttl_secs: asked["ttl"]
            .as_u64()
            .filter(|&t| t > 0)
            .unwrap_or(default_ttl),
    }
}

/// Same endpoint + same request = same key. Fields that don't change the answer are left
/// out, so a missing `stream` and `"stream": false`, or two different `user`s, share an entry.
/// serde_json sorts object keys, so field order doesn't matter either.
pub fn key(endpoint: &str, req: &Value) -> String {
    let mut req = req.clone();
    if let Some(fields) = req.as_object_mut() {
        for field in ["stream", "stream_options", "user"] {
            fields.remove(field);
        }
    }
    format!("ullm:cache:{endpoint}:{}", sha256_hex(&req.to_string()))
}

/// A stored response, as served on a hit
pub fn hit(body: Bytes) -> Response {
    let mut resp = Response::new(Body::from(body));
    let headers = resp.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    headers.insert(HEADER, HeaderValue::from_static("hit"));
    resp
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn same_request_same_key() {
        let a = json!({"model": "m", "messages": [{"role": "user", "content": "hi"}], "temperature": 0});
        let b = json!({"temperature": 0, "stream": false, "user": "u-42",
                       "messages": [{"content": "hi", "role": "user"}], "model": "m"});
        assert_eq!(key("chat", &a), key("chat", &b));

        let other = json!({"model": "m", "messages": [{"role": "user", "content": "bye"}], "temperature": 0});
        assert_ne!(key("chat", &a), key("chat", &other));
        assert_ne!(key("chat", &a), key("embeddings", &a));
    }

    #[test]
    fn control_strips_the_field_and_reads_options() {
        // Off (no Redis): the `cache` field is still removed so providers never see it
        let mut req = json!({"model": "m", "cache": {"no-cache": true}});
        assert_eq!(Cache::new(None, 0).control(&mut req), None);
        assert!(req.get("cache").is_none());

        let full = Control {
            read: true,
            write: true,
            ttl_secs: 60,
        };
        assert_eq!(parse_control(&Value::Null, 60), full);
        assert_eq!(
            parse_control(&json!({"no-cache": true, "no-store": true, "ttl": 600}), 60),
            Control {
                read: false,
                write: false,
                ttl_secs: 600
            }
        );
        assert_eq!(parse_control(&json!({"ttl": 0}), 60), full); // 0 isn't a TTL
    }
}
