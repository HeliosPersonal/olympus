//! Router acceptance tests for `olympus-api` (AC-01, T1).
//!
//! The Rust router must never answer the prototype `/api/**` paths, and every
//! route it declares must stay inside the `/healthz`, `/readyz`, `/api/v1/**`
//! namespace.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use olympus_api::app::{AppState, build_router};
use olympus_platform::VERSION;
use olympus_platform::clock::SystemClock;
use serde_json::{Value, json};
use tower::ServiceExt;

const PROTOTYPE_PATHS: [&str; 6] = [
    "/api/login",
    "/api/logout",
    "/api/session",
    "/api/workspace",
    "/api/telemetry",
    "/api/integrations/infisical/check",
];

async fn send(method: &str, path: &str) -> (StatusCode, Vec<u8>) {
    let app = build_router(AppState::new(
        sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://olympus_app@127.0.0.1:1/none")
            .expect("placeholder database URL must be valid"),
        Arc::new(SystemClock),
    ));
    let request = Request::builder()
        .method(method)
        .uri(path)
        .body(Body::empty())
        .expect("request must build");
    let response = app
        .oneshot(request)
        .await
        .expect("router service is infallible");
    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body must be readable");
    (status, body.to_vec())
}

#[tokio::test]
async fn rust_router_never_serves_prototype_paths() {
    for path in PROTOTYPE_PATHS {
        for method in ["GET", "POST"] {
            let (status, body) = send(method, path).await;
            assert_eq!(
                status,
                StatusCode::NOT_FOUND,
                "{method} {path} must stay on the prototype, the Rust router must answer 404"
            );
            assert!(
                body.is_empty(),
                "{method} {path} 404 must have an empty body"
            );
        }
    }
}

#[tokio::test]
async fn unknown_path_is_404_with_empty_body() {
    let (status, body) = send("GET", "/no-such-route").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.is_empty());
}

#[tokio::test]
async fn healthz_returns_ok_body_without_database() {
    let (status, body) = send("GET", "/healthz").await;
    assert_eq!(status, StatusCode::OK);
    let json: Value = serde_json::from_slice(&body).expect("healthz body must be JSON");
    assert_eq!(
        json,
        json!({"status": "ok", "service": "olympus-api", "version": VERSION})
    );
}

/// Collects every `.route("<path>"` literal in the API crate's source tree.
fn collect_route_literals(dir: &Path, found: &mut Vec<(PathBuf, String)>) {
    for entry in std::fs::read_dir(dir).expect("source directory must be readable") {
        let path = entry.expect("directory entry").path();
        if path.is_dir() {
            collect_route_literals(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let text = std::fs::read_to_string(&path).expect("source file must be readable");
            let mut rest = text.as_str();
            while let Some(index) = rest.find(".route(") {
                let after = rest[index + ".route(".len()..].trim_start();
                if let Some(literal) = after.strip_prefix('"')
                    && let Some(end) = literal.find('"')
                {
                    found.push((path.clone(), literal[..end].to_owned()));
                }
                rest = &rest[index + ".route(".len()..];
            }
        }
    }
}

#[test]
fn rust_routes_stay_in_namespace() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = Vec::new();
    collect_route_literals(&src, &mut found);

    assert!(
        found.iter().any(|(_, path)| path == "/healthz"),
        "the scan must find the /healthz route, found: {found:?}"
    );
    for (file, path) in &found {
        let in_namespace = path == "/healthz" || path == "/readyz" || path.starts_with("/api/v1/");
        assert!(
            in_namespace,
            "route {path} in {} is outside /healthz, /readyz or /api/v1/**",
            file.display()
        );
    }
}
