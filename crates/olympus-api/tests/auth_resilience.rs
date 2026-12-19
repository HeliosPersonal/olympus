use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;

use axum::{Router, http::StatusCode, response::IntoResponse, routing::get};
use olympus_api::auth::{jwks, limits::TokenBucket};
use tokio::sync::Notify;

#[tokio::test]
async fn failed_unknown_key_refresh_is_throttled_and_cached_key_remains_available() {
    let calls = Arc::new(AtomicUsize::new(0));
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let app = Router::new().route("/jwks", get({
        let calls = calls.clone();
        let started = started.clone();
        let release = release.clone();
        move || {
            let calls = calls.clone();
            let started = started.clone();
            let release = release.clone();
            async move {
                if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                    axum::Json(serde_json::json!({"keys":[{"kty":"RSA","kid":"known","n":"AQAB","e":"AQAB"}]})).into_response()
                } else {
                    started.notify_one();
                    release.notified().await;
                    StatusCode::SERVICE_UNAVAILABLE.into_response()
                }
            }
        }
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/jwks", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    assert!(jwks::key(&url, "known").await.is_ok());
    let refresh = tokio::spawn({
        let url = url.clone();
        async move { jwks::key(&url, "unknown").await.is_err() }
    });
    tokio::time::timeout(Duration::from_secs(2), started.notified())
        .await
        .unwrap();
    let cached = tokio::time::timeout(Duration::from_millis(500), jwks::key(&url, "known")).await;
    release.notify_one();
    assert!(
        cached
            .expect("cached key must not wait for refresh")
            .is_ok()
    );
    assert!(refresh.await.unwrap());
    assert!(jwks::key(&url, "another-unknown").await.is_err());
    assert_eq!(
        calls.load(Ordering::SeqCst),
        2,
        "failed refresh must be throttled"
    );
    server.abort();
}

#[test]
fn full_webhook_namespace_does_not_block_ci_or_attempt() {
    let limits = TokenBucket::with_capacity(2);
    assert!(limits.consume("webhook:a", 120.0, 30.0).is_ok());
    assert!(limits.consume("webhook:b", 120.0, 30.0).is_ok());
    assert!(limits.consume("webhook:c", 120.0, 30.0).is_err());
    assert!(limits.consume("ci:one", 30.0, 10.0).is_ok());
    assert!(limits.consume("attempt:one", 120.0, 20.0).is_ok());
}
