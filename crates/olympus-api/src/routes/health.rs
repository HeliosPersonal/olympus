use axum::Json;
use serde_json::{Value, json};

pub async fn healthz() -> Json<Value> {
    Json(json!({
        "status": "ok",
        "service": "olympus-api",
        "version": olympus_platform::VERSION,
    }))
}
