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

async fn session_fixture(expired: bool) -> (TestDb, axum::Router) {
    use olympus_api::{app::build_router_with_auth, auth::config::AuthConfig};
    let db = TestDb::fresh().await;
    sqlx::query("INSERT INTO member (id, issuer, subject, display_name, role) VALUES ('00000000-0000-0000-0000-000000000001', 'https://issuer.example', 'subject', 'Owner', 'owner')")
        .execute(&db.app).await.expect("member fixture");
    sqlx::query("INSERT INTO session (id, token_hash, member_id, csrf_token, auth_time, expires_at) VALUES ('00000000-0000-0000-0000-000000000002', decode('7a16f44e82f892c5db994ff1fe2c468656ad31af77ebe04b1d02be3bf8d4cc8e','hex'), '00000000-0000-0000-0000-000000000001', 'csrf-fixture', now(), now() + ($1 * interval '1 second'))")
        .bind(if expired { -1_i32 } else { 3600_i32 })
        .execute(&db.app).await.expect("session fixture");
    let config = AuthConfig::from_lookup(|key| match key {
        "OLYMPUS_ENV" => Some("development".to_owned()),
        "OLYMPUS_PUBLIC_ORIGIN" => Some("https://olympus.example.com".to_owned()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".to_owned()),
        _ => None,
    })
    .expect("development configuration");
    let router =
        build_router_with_auth(AppState::new(db.app.clone(), Arc::new(SystemClock)), config);
    (db, router)
}

#[tokio::test]
async fn expired_session_is_rejected() {
    let (_db, router) = session_fixture(true).await;
    let response = router
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/session")
                .header("host", "olympus.example.com")
                .header("cookie", "olympus_session=test-session-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn logged_out_session_is_dead() {
    let (_db, router) = session_fixture(false).await;
    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/logout")
                .header("host", "olympus.example.com")
                .header("origin", "https://olympus.example.com")
                .header("x-csrf-token", "csrf-fixture")
                .header("cookie", "olympus_session=test-session-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = router
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/session")
                .header("host", "olympus.example.com")
                .header("cookie", "olympus_session=test-session-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn post_without_csrf_is_403() {
    let (_db, router) = session_fixture(false).await;
    let response = router
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/logout")
                .header("host", "olympus.example.com")
                .header("origin", "https://olympus.example.com")
                .header("cookie", "olympus_session=test-session-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn post_with_foreign_origin_is_403() {
    let (_db, router) = session_fixture(false).await;
    let response = router
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/logout")
                .header("host", "olympus.example.com")
                .header("origin", "https://attacker.example")
                .header("x-csrf-token", "csrf-fixture")
                .header("cookie", "olympus_session=test-session-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn get_on_state_changing_path_is_405() {
    let (_db, router) = session_fixture(false).await;
    let response = router
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/logout")
                .header("host", "olympus.example.com")
                .header("cookie", "olympus_session=test-session-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn active_session_returns_member() {
    let (_db, router) = session_fixture(false).await;
    let response = router
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/session")
                .header("host", "olympus.example.com")
                .header("cookie", "olympus_session=test-session-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["state"], "member");
    assert_eq!(json["member"]["id"], "00000000-0000-0000-0000-000000000001");
    assert_eq!(json["csrf_token"], "csrf-fixture");
}

#[tokio::test]
async fn member_mapping_requires_issuer_and_subject() {
    use olympus_api::auth::session::lookup_member;
    let (db, _router) = session_fixture(false).await;
    let found = lookup_member(&db.app, "https://issuer.example", "subject")
        .await
        .unwrap();
    assert!(found.is_some());
    assert!(
        lookup_member(&db.app, "https://other.example", "subject")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        lookup_member(&db.app, "https://issuer.example", "other")
            .await
            .unwrap()
            .is_none()
    );
}
