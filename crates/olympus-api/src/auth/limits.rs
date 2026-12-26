use crate::error::error;
use axum::{
    body::{Body, to_bytes},
    extract::Request,
    http::StatusCode,
    middleware::Next,
    response::Response,
};
pub async fn body_limit(request: Request, next: Next) -> Response {
    let path = request.uri().path();
    let limit = if path == "/api/v1/machine/ci-results" {
        Some(65_536)
    } else if path == "/api/v1/webhooks/github" {
        Some(1_048_576)
    } else if path == "/api/v1/machine/release-evidence"
        || crate::owner_channel::is_gateway_path(path)
    {
        Some(16_384)
    } else if path.starts_with("/api/v1/machine/release/")
        || (path.starts_with("/api/v1/agent/attempts/") && path.ends_with("/heartbeat"))
    {
        Some(4_096)
    } else if path.starts_with("/api/v1/projects/") && path.ends_with("/decision") {
        Some(16_384)
    } else {
        None
    };
    let Some(limit) = limit else {
        return next.run(request).await;
    };
    let (parts, body) = request.into_parts();
    match tokio::time::timeout(std::time::Duration::from_secs(10), to_bytes(body, limit)).await {
        Ok(Ok(bytes)) => {
            next.run(Request::from_parts(parts, Body::from(bytes)))
                .await
        }
        Ok(Err(_)) => error(StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large"),
        Err(_) => error(StatusCode::REQUEST_TIMEOUT, "request_timeout"),
    }
}

struct Bucket {
    tokens: f64,
    updated: std::time::Instant,
    per_minute: f64,
    burst: f64,
}
pub struct TokenBucket {
    buckets: std::sync::Mutex<std::collections::HashMap<String, Bucket>>,
    capacity: usize,
}
impl Default for TokenBucket {
    fn default() -> Self {
        Self::with_capacity(16_384)
    }
}
impl TokenBucket {
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            buckets: std::sync::Mutex::new(std::collections::HashMap::new()),
            capacity,
        }
    }
    pub fn consume(&self, key: &str, per_minute: f64, burst: f64) -> Result<(), u64> {
        let mut buckets = self
            .buckets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = olympus_platform::clock::monotonic_now();
        let class = |key: &str| {
            if key.starts_with("webhook:") {
                1
            } else if key.starts_with("ci:") {
                2
            } else if key.starts_with("attempt:") {
                3
            } else if key.starts_with("ci-source:") {
                4
            } else if key.starts_with("attempt-source:") {
                5
            } else if key == "machine:owner-channel" {
                6
            } else {
                0
            }
        };
        let count = |buckets: &std::collections::HashMap<String, Bucket>| {
            buckets.keys().filter(|k| class(k) == class(key)).count()
        };
        if !buckets.contains_key(key) && count(&buckets) >= self.capacity {
            buckets.retain(|_, entry| {
                entry.tokens
                    + now.duration_since(entry.updated).as_secs_f64() * entry.per_minute / 60.0
                    < entry.burst
            });
            if count(&buckets) >= self.capacity {
                return Err(60);
            }
        }
        let entry = buckets.entry(key.to_owned()).or_insert(Bucket {
            tokens: burst,
            updated: now,
            per_minute,
            burst,
        });
        entry.tokens = (entry.tokens
            + now.duration_since(entry.updated).as_secs_f64() * entry.per_minute / 60.0)
            .min(burst);
        entry.updated = now;
        entry.per_minute = per_minute;
        entry.burst = burst;
        if entry.tokens >= 1.0 {
            entry.tokens -= 1.0;
            Ok(())
        } else if per_minute <= 0.0 {
            Err(60)
        } else {
            Err(((1.0 - entry.tokens) * 60.0 / per_minute).ceil().max(1.0) as u64)
        }
    }
}
