use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use olympus_api::app::{AppState, build_router};
use olympus_core::{clock::SystemClock, testing::TestDb};
use std::sync::Arc;
use tower::ServiceExt;

#[tokio::test]
async fn spoofed_identity_headers_are_ignored() {
    let db = TestDb::fresh().await;
    for header in [
        "X-Forwarded-User",
        "X-Forwarded-Email",
        "X-Auth-Request-User",
        "Cf-Access-Authenticated-User-Email",
        "Remote-User",
        "X-Olympus-Actor",
    ] {
        let response = build_router(AppState::new(db.app.clone(), Arc::new(SystemClock)))
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/projects/00000000-0000-0000-0000-000000000001/runs")
                    .header(header, "owner@example.com")
                    .header("content-type", "application/json")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::UNAUTHORIZED,
            "header {header}"
        );
    }
}

#[tokio::test]
async fn unlisted_host_is_misdirected() {
    use olympus_api::{app::build_router_with_auth, auth::config::AuthConfig};
    let db = TestDb::fresh().await;
    let config = AuthConfig::from_lookup(|key| match key {
        "OLYMPUS_ENV" => Some("development".to_owned()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".to_owned()),
        _ => None,
    })
    .expect("development configuration");
    let response =
        build_router_with_auth(AppState::new(db.app.clone(), Arc::new(SystemClock)), config)
            .oneshot(
                Request::builder()
                    .uri("/api/v1/auth/session")
                    .header("host", "origin.internal")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
    assert_eq!(response.status(), StatusCode::MISDIRECTED_REQUEST);
}
