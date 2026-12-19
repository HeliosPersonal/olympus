use axum::{
    Json,
    body::{Body, to_bytes},
    extract::Request,
    http::StatusCode,
    middleware::Next,
    response::{IntoResponse, Response},
};
pub async fn body_limit(request: Request, next: Next) -> Response {
    let path = request.uri().path();
    let limit = if path == "/api/v1/machine/ci-results" {
        Some(65_536)
    } else if path == "/api/v1/webhooks/github" {
        Some(1_048_576)
    } else if path.starts_with("/api/v1/agent/attempts/") && path.ends_with("/heartbeat") {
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
    match to_bytes(body,limit).await {Ok(bytes)=>next.run(Request::from_parts(parts,Body::from(bytes))).await,Err(_)=>(StatusCode::PAYLOAD_TOO_LARGE,Json(serde_json::json!({"error":{"code":"payload_too_large","message":"payload_too_large"}}))).into_response()}
}

#[derive(Default)]
pub struct TokenBucket(
    std::sync::Mutex<std::collections::HashMap<String, (f64, std::time::Instant)>>,
);
impl TokenBucket {
    pub fn consume(&self, key: &str, per_minute: f64, burst: f64) -> Result<(), u64> {
        let mut buckets = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = std::time::Instant::now();
        let entry = buckets.entry(key.to_owned()).or_insert((burst, now));
        entry.0 =
            (entry.0 + now.duration_since(entry.1).as_secs_f64() * per_minute / 60.0).min(burst);
        entry.1 = now;
        if entry.0 >= 1.0 {
            entry.0 -= 1.0;
            Ok(())
        } else {
            Err(((1.0 - entry.0) * 60.0 / per_minute).ceil().max(1.0) as u64)
        }
    }
}
