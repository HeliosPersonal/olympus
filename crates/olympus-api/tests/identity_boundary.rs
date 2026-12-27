// reason: test code may read the environment and the wall clock
#![allow(clippy::disallowed_methods)]
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use olympus_api::app::AppState;
use olympus_platform::clock::SystemClock;
use olympus_testkit::TestDb;
use std::sync::Arc;
use tower::ServiceExt;

#[tokio::test]
async fn spoofed_identity_headers_are_ignored() {
    let (_db, router) = session_fixture(false).await;
    for header in [
        "X-Forwarded-User",
        "X-Forwarded-Email",
        "X-Auth-Request-User",
        "Cf-Access-Authenticated-User-Email",
        "Remote-User",
        "X-Olympus-Actor",
    ] {
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/projects/00000000-0000-0000-0000-000000000001/runs")
                    .header("host", "olympus.example.com")
                    .header(header, "owner@example.com")
                    .header("content-type", "application/json")
                    .body(Body::from("{}"))
                    .expect("test fixture must be valid"),
            )
            .await
            .expect("test fixture must be valid");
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
                    .expect("test fixture must be valid"),
            )
            .await
            .expect("test fixture must be valid");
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
                .expect("test fixture must be valid"),
        )
        .await
        .expect("test fixture must be valid");
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn logged_out_session_is_dead() {
    let (db, router) = session_fixture(false).await;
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
                .expect("test fixture must be valid"),
        )
        .await
        .expect("test fixture must be valid");
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let audits: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_event WHERE event_name = 'auth.session.revoked'",
    )
    .fetch_one(&db.app)
    .await
    .expect("test fixture must be valid");
    assert_eq!(audits, 1);
    let response = router
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/session")
                .header("host", "olympus.example.com")
                .header("cookie", "olympus_session=test-session-token")
                .body(Body::empty())
                .expect("test fixture must be valid"),
        )
        .await
        .expect("test fixture must be valid");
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
                .expect("test fixture must be valid"),
        )
        .await
        .expect("test fixture must be valid");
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
                .expect("test fixture must be valid"),
        )
        .await
        .expect("test fixture must be valid");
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
                .expect("test fixture must be valid"),
        )
        .await
        .expect("test fixture must be valid");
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
                .expect("test fixture must be valid"),
        )
        .await
        .expect("test fixture must be valid");
    assert_eq!(response.status(), StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("test fixture must be valid");
    let json: serde_json::Value =
        serde_json::from_slice(&body).expect("test fixture must be valid");
    assert_eq!(json["state"], "member");
    assert_eq!(json["member"]["id"], "00000000-0000-0000-0000-000000000001");
    assert_eq!(json["csrf_token"], "csrf-fixture");
}

#[tokio::test]
async fn member_mapping_requires_issuer_and_subject() {
    use olympus_postgres::identity::lookup_member;
    let (db, _router) = session_fixture(false).await;
    let found = lookup_member(&db.app, "https://issuer.example", "subject")
        .await
        .expect("test fixture must be valid");
    assert!(found.is_some());
    assert!(
        lookup_member(&db.app, "https://other.example", "subject")
            .await
            .expect("test fixture must be valid")
            .is_none()
    );
    assert!(
        lookup_member(&db.app, "https://issuer.example", "other")
            .await
            .expect("test fixture must be valid")
            .is_none()
    );
}

#[tokio::test]
async fn concurrent_owner_claims_yield_one_owner() {
    use olympus_api::{app::build_router_with_auth, auth::config::AuthConfig};
    use sha2::{Digest, Sha256};
    let db = TestDb::fresh().await;
    for i in 0..10_u128 {
        let token = format!("pending-token-{i}");
        sqlx::query("INSERT INTO session (id, token_hash, pending_issuer, pending_subject, csrf_token, auth_time, expires_at) VALUES ($1, $2, 'https://issuer.example', $3, 'csrf-fixture', now(), now() + interval '1 hour')")
            .bind(olympus_testkit::new_id())
            .bind(Sha256::digest(token.as_bytes()).to_vec()).bind(format!("subject-{i}"))
            .execute(&db.app).await.expect("test fixture must be valid");
    }
    let config = AuthConfig::from_lookup(|key| match key {
        "OLYMPUS_ENV" => Some("development".to_owned()),
        "OLYMPUS_PUBLIC_ORIGIN" => Some("https://olympus.example.com".to_owned()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".to_owned()),
        _ => None,
    })
    .expect("test fixture must be valid");
    let router =
        build_router_with_auth(AppState::new(db.app.clone(), Arc::new(SystemClock)), config);
    let mut tasks = tokio::task::JoinSet::new();
    for i in 0..10 {
        let router = router.clone();
        tasks.spawn(async move {
            router
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/api/v1/auth/claim-owner")
                        .header("host", "olympus.example.com")
                        .header("origin", "https://olympus.example.com")
                        .header("x-csrf-token", "csrf-fixture")
                        .header("cookie", format!("olympus_session=pending-token-{i}"))
                        .body(Body::empty())
                        .expect("test fixture must be valid"),
                )
                .await
                .expect("test fixture must be valid")
                .status()
        });
    }
    let mut created = 0;
    let mut conflict = 0;
    while let Some(result) = tasks.join_next().await {
        match result.expect("test fixture must be valid") {
            StatusCode::CREATED => created += 1,
            StatusCode::CONFLICT => conflict += 1,
            other => panic!("unexpected claim status: {other}"),
        }
    }
    assert_eq!((created, conflict), (1, 9));
    let owners: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM member WHERE role = 'owner' AND status = 'active'",
    )
    .fetch_one(&db.app)
    .await
    .expect("test fixture must be valid");
    assert_eq!(owners, 1);
}

#[test]
fn production_config_rejects_missing_identity_settings() {
    use olympus_api::auth::config::AuthConfig;
    assert!(AuthConfig::from_lookup(|_| None).is_err());
    assert!(
        AuthConfig::from_lookup(|key| match key {
            "OLYMPUS_ENV" => Some("production".to_owned()),
            "OLYMPUS_PUBLIC_ORIGIN" => Some("https://olympus.example.com".to_owned()),
            "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".to_owned()),
            _ => None,
        })
        .is_err()
    );
}

#[test]
fn principal_enforces_owner_and_observer_project_permissions() {
    use olympus_api::auth::principal::{HumanPrincipal, MemberRole, Principal};
    use olympus_domain::{ids::MemberId, ids::ProjectId};
    use olympus_testkit::new_id;
    let allowed = ProjectId(new_id());
    let other = ProjectId(new_id());
    let make = |role, project_ids| {
        Principal::Human(HumanPrincipal {
            member_id: MemberId(new_id()),
            role,
            project_ids,
            session_id: new_id(),
            auth_time: chrono::Utc::now(),
        })
    };
    let owner = make(MemberRole::Owner, vec![]);
    assert!(owner.can_read_project(allowed));
    assert!(owner.can_write_project(other));
    let observer = make(MemberRole::Observer, vec![allowed]);
    assert!(observer.can_read_project(allowed));
    assert!(!observer.can_write_project(allowed));
    assert!(!observer.can_read_project(other));
    assert!(!observer.can_write_project(other));
}

#[test]
fn production_process_rejects_missing_auth_config_before_starting() {
    use std::{
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    let mut child = Command::new(env!("CARGO_BIN_EXE_olympus-api"))
        .env_clear()
        .env("OLYMPUS_ENV", "production")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("test fixture must be valid");
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if let Some(status) = child.try_wait().expect("test fixture must be valid") {
            assert!(!status.success(), "startup must fail without auth settings");
            break;
        }
        if Instant::now() >= deadline {
            child.kill().expect("test fixture must be valid");
            child.wait().expect("test fixture must be valid");
            panic!("process started without required production auth settings");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[tokio::test]
async fn revoked_member_loses_access_on_next_request() {
    let (db, router) = session_fixture(false).await;
    let request = || {
        Request::builder()
            .uri("/api/v1/auth/session")
            .header("host", "olympus.example.com")
            .header("cookie", "olympus_session=test-session-token")
            .body(Body::empty())
            .expect("test fixture must be valid")
    };
    assert_eq!(
        router
            .clone()
            .oneshot(request())
            .await
            .expect("test fixture must be valid")
            .status(),
        StatusCode::OK
    );
    sqlx::query("UPDATE member SET status = 'revoked', revoked_at = now() WHERE id = '00000000-0000-0000-0000-000000000001'")
        .execute(&db.app).await.expect("test fixture must be valid");
    let status = router
        .oneshot(request())
        .await
        .expect("test fixture must be valid")
        .status();
    assert!(
        status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN,
        "{status}"
    );
}

#[tokio::test]
async fn observer_cannot_manage_members() {
    let (db, router) = session_fixture(false).await;
    sqlx::query("INSERT INTO member (id, issuer, subject, display_name, role) VALUES ('00000000-0000-0000-0000-000000000003', 'https://issuer.example', 'observer', 'Observer', 'observer')")
        .execute(&db.app).await.expect("test fixture must be valid");
    sqlx::query("UPDATE session SET member_id = '00000000-0000-0000-0000-000000000003'")
        .execute(&db.app)
        .await
        .expect("test fixture must be valid");
    let response = router.oneshot(Request::builder().method("POST").uri("/api/v1/members")
        .header("host", "olympus.example.com").header("origin", "https://olympus.example.com")
        .header("x-csrf-token", "csrf-fixture").header("cookie", "olympus_session=test-session-token")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"issuer":"https://issuer.example","subject":"other","display_name":"Other","role":"observer","project_ids":[]}"#)).expect("test fixture must be valid")).await.expect("test fixture must be valid");
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn claim_subject_restriction_is_enforced() {
    use olympus_api::{app::build_router_with_auth, auth::config::AuthConfig};
    let (db, _) = session_fixture(false).await;
    sqlx::query("UPDATE session SET member_id = NULL, pending_issuer = 'https://issuer.example', pending_subject = 'other'")
        .execute(&db.app).await.expect("test fixture must be valid");
    let config = AuthConfig::from_lookup(|key| match key {
        "OLYMPUS_ENV" => Some("development".to_owned()),
        "OLYMPUS_PUBLIC_ORIGIN" => Some("https://olympus.example.com".to_owned()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".to_owned()),
        "OLYMPUS_OWNER_CLAIM_SUBJECT" => Some("allowed-subject".to_owned()),
        _ => None,
    })
    .expect("test fixture must be valid");
    let router =
        build_router_with_auth(AppState::new(db.app.clone(), Arc::new(SystemClock)), config);
    let response = router
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/claim-owner")
                .header("host", "olympus.example.com")
                .header("origin", "https://olympus.example.com")
                .header("x-csrf-token", "csrf-fixture")
                .header("cookie", "olympus_session=test-session-token")
                .body(Body::empty())
                .expect("test fixture must be valid"),
        )
        .await
        .expect("test fixture must be valid");
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("test fixture must be valid");
    let json: serde_json::Value =
        serde_json::from_slice(&body).expect("test fixture must be valid");
    assert_eq!(json["error"]["code"], "claim_not_allowed");
}

#[tokio::test]
async fn authorize_redirect_has_pkce_and_state() {
    use olympus_api::{app::build_router_with_auth, auth::config::AuthConfig};
    let db = TestDb::fresh().await;
    let config = AuthConfig::from_lookup(|key| match key {
        "OLYMPUS_ENV" => Some("development".to_owned()),
        "OLYMPUS_PUBLIC_ORIGIN" => Some("https://olympus.example.com".to_owned()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".to_owned()),
        "OLYMPUS_OIDC_ISSUER" => Some("https://id.example/realm".to_owned()),
        "OLYMPUS_OIDC_CLIENT_ID" => Some("olympus".to_owned()),
        "OLYMPUS_OIDC_AUTHORIZE_URL" => Some("https://id.example/authorize".to_owned()),
        _ => None,
    })
    .expect("test fixture must be valid");
    let router =
        build_router_with_auth(AppState::new(db.app.clone(), Arc::new(SystemClock)), config);
    let response = router
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/login?return_to=%2Fprojects&reauth=1")
                .header("host", "olympus.example.com")
                .body(Body::empty())
                .expect("test fixture must be valid"),
        )
        .await
        .expect("test fixture must be valid");
    assert_eq!(response.status(), StatusCode::FOUND);
    let location = response
        .headers()
        .get("location")
        .expect("test fixture must be valid")
        .to_str()
        .expect("test fixture must be valid");
    let params: std::collections::HashMap<_, _> = location
        .split_once('?')
        .expect("test fixture must be valid")
        .1
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .collect();
    assert_eq!(params.get("response_type").copied(), Some("code"));
    assert_eq!(params.get("client_id").copied(), Some("olympus"));
    assert_eq!(params.get("code_challenge_method").copied(), Some("S256"));
    assert_eq!(params.get("prompt").copied(), Some("login"));
    assert_eq!(params.get("max_age").copied(), Some("0"));
    for key in ["state", "nonce", "code_challenge"] {
        assert!(params.get(key).is_some_and(|v| !v.is_empty()), "{key}");
    }
}

#[tokio::test]
async fn missing_access_token_is_rejected() {
    use olympus_api::{app::build_router_with_auth, auth::config::AuthConfig};
    let db = TestDb::fresh().await;
    let config = AuthConfig::from_lookup(|key| match key {
        "OLYMPUS_ENV" => Some("production".into()),
        "OLYMPUS_WEBHOOK_INGRESS_ATTESTATION" => {
            Some("authenticated-source-and-protected-headers".into())
        }
        "OLYMPUS_TRUSTED_PROXY_CIDRS" => Some("127.0.0.1/32".into()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
        "OLYMPUS_PUBLIC_ORIGIN" => Some("https://olympus.example.com".into()),
        "OLYMPUS_OIDC_CLIENT_ID" => Some("olympus".into()),
        "OLYMPUS_OIDC_CLIENT_SECRET" => Some("fake-secret".into()),
        "OLYMPUS_CF_ACCESS_AUD" => Some("fake-audience".into()),
        "OLYMPUS_OIDC_ISSUER"
        | "OLYMPUS_OIDC_AUTHORIZE_URL"
        | "OLYMPUS_OIDC_TOKEN_URL"
        | "OLYMPUS_OIDC_JWKS_URL"
        | "OLYMPUS_CF_ACCESS_ISSUER"
        | "OLYMPUS_CF_ACCESS_JWKS_URL" => Some("https://identity.example/test".into()),
        _ => None,
    })
    .expect("test fixture must be valid");
    let router =
        build_router_with_auth(AppState::new(db.app.clone(), Arc::new(SystemClock)), config);
    let response = router
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/session")
                .header("host", "olympus.example.com")
                .body(Body::empty())
                .expect("test fixture must be valid"),
        )
        .await
        .expect("test fixture must be valid");
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("test fixture must be valid");
    let body: serde_json::Value =
        serde_json::from_slice(&bytes).expect("test fixture must be valid");
    assert_eq!(body["error"]["code"], "access_token_required");
}

#[tokio::test]
async fn oversized_body_is_413() {
    let (_db, router) = session_fixture(false).await;
    for (path, limit) in [
        ("/api/v1/machine/ci-results", 65_536),
        ("/api/v1/webhooks/github", 1_048_576),
        (
            "/api/v1/agent/attempts/00000000-0000-0000-0000-000000000001/heartbeat",
            4_096,
        ),
    ] {
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(path)
                    .header("host", "olympus.example.com")
                    .body(Body::from(vec![b'x'; limit + 1]))
                    .expect("test fixture must be valid"),
            )
            .await
            .expect("test fixture must be valid");
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE, "{path}");
    }
}

#[tokio::test]
async fn member_creation_and_revoke_are_audited() {
    let (db, router) = session_fixture(false).await;
    let create = Request::builder().method("POST").uri("/api/v1/members")
        .header("host", "olympus.example.com").header("origin", "https://olympus.example.com")
        .header("x-csrf-token", "csrf-fixture").header("cookie", "olympus_session=test-session-token")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"issuer":"https://issuer.example","subject":"observer","display_name":"Observer","role":"observer","project_ids":[]}"#)).expect("test fixture must be valid");
    let response = router
        .clone()
        .oneshot(create)
        .await
        .expect("test fixture must be valid");
    assert_eq!(response.status(), StatusCode::CREATED);
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("test fixture must be valid");
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).expect("test fixture must be valid");
    let id = value["member"]["id"]
        .as_str()
        .expect("test fixture must be valid");
    let revoke = Request::builder()
        .method("POST")
        .uri(format!("/api/v1/members/{id}/revoke"))
        .header("host", "olympus.example.com")
        .header("origin", "https://olympus.example.com")
        .header("x-csrf-token", "csrf-fixture")
        .header("cookie", "olympus_session=test-session-token")
        .body(Body::empty())
        .expect("test fixture must be valid");
    assert_eq!(
        router
            .oneshot(revoke)
            .await
            .expect("test fixture must be valid")
            .status(),
        StatusCode::NO_CONTENT
    );
    for event in ["auth.member.created", "auth.member.revoked"] {
        let count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM audit_event WHERE event_name = $1")
                .bind(event)
                .fetch_one(&db.app)
                .await
                .expect("test fixture must be valid");
        assert_eq!(count, 1, "{event}");
    }
}

#[tokio::test]
async fn callback_rejects_unknown_state() {
    let (db, router) = session_fixture(false).await;
    let response = router
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/callback?code=fake&state=unknown")
                .header("host", "olympus.example.com")
                .body(Body::empty())
                .expect("test fixture must be valid"),
        )
        .await
        .expect("test fixture must be valid");
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("test fixture must be valid");
    let body: serde_json::Value =
        serde_json::from_slice(&bytes).expect("test fixture must be valid");
    assert_eq!(body["error"]["code"], "invalid_state");
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_event WHERE event_name = 'auth.login.rejected'",
    )
    .fetch_one(&db.app)
    .await
    .expect("test fixture must be valid");
    assert_eq!(count, 1);
}

#[tokio::test]
async fn role_change_is_audited() {
    let (db, router) = session_fixture(false).await;
    sqlx::query("INSERT INTO member (id, issuer, subject, display_name, role) VALUES ('00000000-0000-0000-0000-000000000003', 'https://issuer.example', 'observer', 'Observer', 'observer')")
        .execute(&db.app).await.expect("test fixture must be valid");
    let response = router
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/members/00000000-0000-0000-0000-000000000003/role")
                .header("host", "olympus.example.com")
                .header("origin", "https://olympus.example.com")
                .header("x-csrf-token", "csrf-fixture")
                .header("cookie", "olympus_session=test-session-token")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"role":"observer","project_ids":[]}"#))
                .expect("test fixture must be valid"),
        )
        .await
        .expect("test fixture must be valid");
    assert!(response.status().is_success(), "{}", response.status());
    let payload: serde_json::Value = sqlx::query_scalar(
        "SELECT payload FROM audit_event WHERE event_name = 'auth.member.role_changed'",
    )
    .fetch_one(&db.app)
    .await
    .expect("test fixture must be valid");
    assert!(payload.get("old").is_some(), "{payload}");
    assert!(payload.get("new").is_some(), "{payload}");
}

#[tokio::test]
async fn login_rejects_external_return_to() {
    let (_db, router) = session_fixture(false).await;
    for value in ["%2F%2Fevil.example", "https%3A%2F%2Fevil.example"] {
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/v1/auth/login?return_to={value}"))
                    .header("host", "olympus.example.com")
                    .body(Body::empty())
                    .expect("test fixture must be valid"),
            )
            .await
            .expect("test fixture must be valid");
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("test fixture must be valid");
        let body: serde_json::Value =
            serde_json::from_slice(&bytes).expect("test fixture must be valid");
        assert_eq!(body["error"]["code"], "invalid_return_to");
    }
}

#[tokio::test]
async fn login_attempt_expires_after_600_seconds() {
    let (db, router) = session_fixture(false).await;
    sqlx::query("INSERT INTO login_attempt (state, nonce, code_verifier, return_to, reauth, created_at, expires_at) VALUES ('old-state', 'nonce', 'verifier', '/', false, now() - interval '601 seconds', now() - interval '1 second')")
        .execute(&db.app).await.expect("test fixture must be valid");
    let response = router
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/callback?code=fake&state=old-state")
                .header("host", "olympus.example.com")
                .body(Body::empty())
                .expect("test fixture must be valid"),
        )
        .await
        .expect("test fixture must be valid");
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("test fixture must be valid");
    let body: serde_json::Value =
        serde_json::from_slice(&bytes).expect("test fixture must be valid");
    assert_eq!(body["error"]["code"], "invalid_state");
}

const FAKE_RSA_PRIVATE_KEY: &str = r#"-----BEGIN PRIVATE KEY-----
MIIEvAIBADANBgkqhkiG9w0BAQEFAASCBKYwggSiAgEAAoIBAQC2XYeuF8RxbyRn
m0U0IeV8yXmiMKBd93Vy0F3cX3d76KXyAmCn9+ugvscFvmUCgfCw5+gvEiAO1Ah9
IjZfoyOyAe3VL1tAwOKrXzSNlcEBghma0WFMIKsiEkvMGCAyN84LEjigTV8QIv2y
7KnlxR81+/X1Ktctg1sT1ITuawcs6XzOxHh14O+djy2XiyiUYyAh+F1v/tHP+9oc
7Bz2ifYAepeEqlDr5PF7jdooKQVKuwx0YZjXDfcKeLuq7NMmrj1P1e4/ih3sSAhX
vmVn8WOhPxGh68VJ34LamaiJ69Xie9LHPyUR2TAqFEp1P8ezC/5Wx3RE7y7BzMd3
/rM8YhgpAgMBAAECggEALZihDfQ/V6VUUttNqEU5XcP6N4U084mlwfk7Hph4BXEb
3LCffh/MuDo7BMKf+sqGZZT2Rp6fiVWWccMWGT9u81jsIDtg84XGptZ9C1GAGmJv
CHiFfUVFxJUSgosdsbCmQbpikiIGPMCi8hOePybUMOk4i/4UIvsO0Jx4SCxWdPHX
ltoblwCGwiT2qcEE5NUmPT1wMeAjoQayaxqnZQluJ9Z/FeiOVZnd4OsSIVARvMbq
VlM09yg5AaFCCkN7FN6LnOaqGrtHjCHsI5tuVxixBAFD6JOvhqOylLxH1Wnu+3Ba
5HyzB9pRiWRlDeku3miQMnlg0mJgkixchBC4szYJAQKBgQDslO2a9YE+RJg/J/dz
itZ9dIMnMkBkc1iQtZhcK8CO+1jN0vIJu9txXwezmyXiU7lbmKkEabp+S2eRJwz9
QEQJToyxrvaQRkIISxmkwDazdzTgLkUQwcPdq6H0cvbnVcdB0G8s4TbLUPazZHVp
FlGZY1I0BHzDm8vrHAFk7uE7uQKBgQDFVWc3OSF0QDDRZZ1KJXuW7ESKBd7WVLI7
KJFs3qV7X2xbq4nnqmTfVmiLSFR8ONUFzBrkMWCXrrCe2icOS0CLYMUkq70rO3Nz
iuqGr25SGjGQkU9m2Tw3SKt0Mi0DNpHouLOLAdZ1qb9YOYglkCUPMfz+03EHXuta
RlkIX/VX8QKBgHldXRblYsvivIeJpTOswaPSJYXyDX56fbCet+5ws3OmFURhNrEv
ob9jFLxalvCoKqqGgg41fupTHGomMk+orD5qAVsVen9Ay5cdj6YoxOcD/CgVFHEo
NaZ96bNRVsAODQ4CM0Y+srFSc3xLyL+EJ5Acl4r/0lE2l0GhOEXjFcBhAoGAXzDJ
b4wxpSBp7Dj2XRQjwDQNA/+89Os6Zus0662jahYn8TiYd5ZsvoeyOq4TgzDvIbLJ
rhZboA/2x0o42N5YLmPp9byarkYpdS0n4PyzXQuhqTlPci+MqqZ1fsHNkOU8EWU3
xvCGAZB26xoloOkd12ynvE1HEuUo5w1UWYPgmCECgYBqBJDeorn19sKQOaWBD974
LUv+6oIwxjKlqLl/shdBOWw9452wkP7OJozFe2FlVy+ZiOmCGoxT7aU6C9J92yH0
OzkCQYlMAUPx++a3TilUSPlzkKaPm064tWKojyDngnJ+41S46ZPWbFJJKrwmuzfy
+Ro1b2jGN/haHW4ZA7DPKQ==
-----END PRIVATE KEY-----
"#;
const FAKE_RSA_MODULUS: &str = "tl2HrhfEcW8kZ5tFNCHlfMl5ojCgXfd1ctBd3F93e-il8gJgp_froL7HBb5lAoHwsOfoLxIgDtQIfSI2X6MjsgHt1S9bQMDiq180jZXBAYIZmtFhTCCrIhJLzBggMjfOCxI4oE1fECL9suyp5cUfNfv19SrXLYNbE9SE7msHLOl8zsR4deDvnY8tl4solGMgIfhdb_7Rz_vaHOwc9on2AHqXhKpQ6-Txe43aKCkFSrsMdGGY1w33Cni7quzTJq49T9XuP4od7EgIV75lZ_FjoT8RoevFSd-C2pmoievV4nvSxz8lEdkwKhRKdT_Hswv-Vsd0RO8uwczHd_6zPGIYKQ";

async fn callback_fixture(case: &str) -> (StatusCode, serde_json::Value) {
    use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
    use olympus_api::{app::build_router_with_auth, auth::config::AuthConfig};
    let db = TestDb::fresh().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("test fixture must be valid");
    let issuer = format!(
        "http://{}",
        listener.local_addr().expect("test fixture must be valid")
    );
    let config = AuthConfig::from_lookup(|key| match key {
        "OLYMPUS_ENV" => Some("development".into()),
        "OLYMPUS_PUBLIC_ORIGIN" => Some("https://olympus.example.com".into()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
        "OLYMPUS_OIDC_ISSUER" => Some(issuer.clone()),
        "OLYMPUS_OIDC_CLIENT_ID" => Some("olympus".into()),
        "OLYMPUS_OIDC_CLIENT_SECRET" => Some("fake-secret".into()),
        "OLYMPUS_OIDC_TOKEN_URL" => Some(format!("{issuer}/token")),
        "OLYMPUS_OIDC_JWKS_URL" => Some(format!("{issuer}/jwks")),
        "OLYMPUS_OIDC_AUTHORIZE_URL" => Some(format!("{issuer}/authorize")),
        _ => None,
    })
    .expect("configuration");
    if case == "member" {
        sqlx::query("INSERT INTO member (id,issuer,subject,display_name,role) VALUES ('00000000-0000-0000-0000-000000000001',$1,'unknown-subject','Owner','owner')").bind(&issuer).execute(&db.app).await.expect("insert active member fixture");
    }
    let router =
        build_router_with_auth(AppState::new(db.app.clone(), Arc::new(SystemClock)), config);
    let login = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/login")
                .header("host", "olympus.example.com")
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("login");
    assert_eq!(login.status(), StatusCode::FOUND);
    let cookie = login
        .headers()
        .get("set-cookie")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .unwrap_or("")
        .to_owned();
    let (state, nonce): (String, String) = sqlx::query_as("SELECT state, nonce FROM login_attempt")
        .fetch_one(&db.app)
        .await
        .expect("login attempt");
    let now = chrono::Utc::now().timestamp();
    let claims = serde_json::json!({"iss":if case == "issuer" { "https://wrong.example" } else { &issuer },
        "sub":"unknown-subject", "aud":if case == "audience" {"wrong"} else {"olympus"},
        "exp":if case == "expired" {now-120} else {now+300}, "iat":now,
        "auth_time":if case == "future_auth_time" {now+120} else {now}, "nonce":if case == "nonce" {"wrong"} else {&nonce}});
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some("fixture-key".into());
    let token = encode(
        &header,
        &claims,
        &EncodingKey::from_rsa_pem(FAKE_RSA_PRIVATE_KEY.as_bytes())
            .expect("test fixture must be valid"),
    )
    .expect("test fixture must be valid");
    let token = if case == "signature" {
        let (prefix, signature) = token.rsplit_once('.').expect("test fixture must be valid");
        let replacement = if signature.starts_with('A') { "B" } else { "A" };
        format!("{prefix}.{replacement}{}", &signature[1..])
    } else {
        token
    };
    let jwks = serde_json::json!({"keys":[{"kty":"RSA","kid":"fixture-key","use":"sig","alg":"RS256","n":FAKE_RSA_MODULUS,"e":"AQAB"}]});
    let server =
        axum::Router::new()
            .route(
                "/token",
                axum::routing::post(move || {
                    let token = token.clone();
                    async move {
                        axum::Json(serde_json::json!({"id_token":token,"token_type":"Bearer"}))
                    }
                }),
            )
            .route(
                "/jwks",
                axum::routing::get(move || {
                    let jwks = jwks.clone();
                    async move { axum::Json(jwks) }
                }),
            );
    let handle = tokio::spawn(async move {
        axum::serve(listener, server)
            .await
            .expect("test fixture must be valid")
    });
    let response = router
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/auth/callback?code=fake&state={state}"))
                .header("host", "olympus.example.com")
                .header("cookie", if case == "no_cookie" { "" } else { &cookie })
                .body(Body::empty())
                .expect("test fixture must be valid"),
        )
        .await
        .expect("test fixture must be valid");
    let status = response.status();
    if case == "valid" && status == StatusCode::FOUND {
        let cookie = response
            .headers()
            .get("set-cookie")
            .expect("pending session cookie")
            .to_str()
            .expect("test fixture must be valid");
        assert!(
            cookie.contains("HttpOnly")
                && cookie.contains("Secure")
                && cookie.contains("SameSite=Lax")
        );
        let pending: i64 = sqlx::query_scalar("SELECT count(*) FROM session WHERE member_id IS NULL AND pending_issuer = $1 AND pending_subject = 'unknown-subject'")
            .bind(&issuer).fetch_one(&db.app).await.expect("test fixture must be valid");
        assert_eq!(pending, 1);
    } else if case == "member" && status == StatusCode::FOUND {
        let actual: chrono::DateTime<chrono::Utc> = sqlx::query_scalar(
            "SELECT auth_time FROM session WHERE member_id='00000000-0000-0000-0000-000000000001'",
        )
        .fetch_one(&db.app)
        .await
        .expect("load member session auth time");
        assert_eq!(actual.timestamp(), now);
        assert!(response.headers().get("set-cookie").is_some());
    } else if case != "valid" && case != "member" && status == StatusCode::BAD_REQUEST {
        let rejected: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM audit_event WHERE event_name = 'auth.login.rejected'",
        )
        .fetch_one(&db.app)
        .await
        .expect("test fixture must be valid");
        assert_eq!(rejected, 1, "{case}");
        let sessions: i64 = sqlx::query_scalar("SELECT count(*) FROM session")
            .fetch_one(&db.app)
            .await
            .expect("test fixture must be valid");
        assert_eq!(sessions, 0, "{case}");
    }
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("test fixture must be valid");
    let body = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
    handle.abort();
    (status, body)
}

#[tokio::test]
async fn callback_rejects_valid_state_without_initiating_browser_cookie() {
    let (status, _) = callback_fixture("no_cookie").await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "a valid state alone must not authenticate another browser"
    );
}

#[tokio::test]
async fn login_rejects_wrong_issuer_audience_expiry_and_nonce() {
    assert_eq!(
        callback_fixture("valid").await.0,
        StatusCode::FOUND,
        "valid control"
    );
    for case in ["issuer", "audience", "expired", "nonce", "signature"] {
        let (status, _) = callback_fixture(case).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{case}");
    }
}

#[tokio::test]
async fn active_member_login_records_verified_auth_time() {
    assert_eq!(callback_fixture("member").await.0, StatusCode::FOUND);
}

#[tokio::test]
async fn callback_rejects_auth_time_more_than_60_seconds_in_future() {
    let (status, _) = callback_fixture("future_auth_time").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn project_grant_replacement_revokes_and_restores_without_delete() {
    use olympus_domain::{domain::actor::Actor, ids::MemberId};
    use olympus_postgres::workflow::seed::create_project_with_default_workflow;
    use olympus_testkit::new_id;
    let (db, router) = session_fixture(false).await;
    let actor = Actor::Owner(MemberId(new_id()));
    let a = create_project_with_default_workflow(&db.app, &SystemClock, "grant-a", "A", &actor)
        .await
        .expect("test fixture must be valid");
    let b = create_project_with_default_workflow(&db.app, &SystemClock, "grant-b", "B", &actor)
        .await
        .expect("test fixture must be valid");
    sqlx::query("INSERT INTO member (id, issuer, subject, display_name, role) VALUES ('00000000-0000-0000-0000-000000000003', 'https://issuer.example', 'observer', 'Observer', 'observer')")
        .execute(&db.app).await.expect("test fixture must be valid");
    sqlx::query("INSERT INTO project_grant (member_id, project_id) VALUES ('00000000-0000-0000-0000-000000000003', $1)")
        .bind(a.as_uuid()).execute(&db.app).await.expect("test fixture must be valid");
    for (selected, removed) in [(b, a), (a, b)] {
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/members/00000000-0000-0000-0000-000000000003/role")
                    .header("host", "olympus.example.com")
                    .header("origin", "https://olympus.example.com")
                    .header("x-csrf-token", "csrf-fixture")
                    .header("cookie", "olympus_session=test-session-token")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({"role":"observer","project_ids":[selected.to_string()]})
                            .to_string(),
                    ))
                    .expect("test fixture must be valid"),
            )
            .await
            .expect("test fixture must be valid");
        assert!(response.status().is_success(), "{}", response.status());
        let active: bool = sqlx::query_scalar("SELECT revoked_at IS NULL FROM project_grant WHERE member_id = '00000000-0000-0000-0000-000000000003' AND project_id = $1")
            .bind(selected.as_uuid()).fetch_one(&db.app).await.expect("test fixture must be valid");
        let revoked: bool = sqlx::query_scalar("SELECT revoked_at IS NOT NULL FROM project_grant WHERE member_id = '00000000-0000-0000-0000-000000000003' AND project_id = $1")
            .bind(removed.as_uuid()).fetch_one(&db.app).await.expect("test fixture must be valid");
        assert!(active && revoked);
    }
}

#[tokio::test]
async fn callback_rejects_replayed_state() {
    let (db, router) = session_fixture(false).await;
    sqlx::query("INSERT INTO login_attempt (state, nonce, code_verifier, return_to, reauth, created_at, expires_at, consumed_at) VALUES ('used-state', 'nonce', 'verifier', '/', false, now(), now() + interval '10 minutes', now())")
        .execute(&db.app).await.expect("test fixture must be valid");
    let response = router
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/callback?code=fake&state=used-state")
                .header("host", "olympus.example.com")
                .body(Body::empty())
                .expect("test fixture must be valid"),
        )
        .await
        .expect("test fixture must be valid");
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("test fixture must be valid");
    let body: serde_json::Value =
        serde_json::from_slice(&bytes).expect("test fixture must be valid");
    assert_eq!(body["error"]["code"], "invalid_state");
}

#[test]
fn requires_fresh_auth_table() {
    use olympus_api::routes::decisions::requires_fresh_auth;
    for (scope, expected) in [
        (None, false),
        (Some("production"), true),
        (Some("rollback"), true),
        (Some("other"), false),
    ] {
        assert_eq!(requires_fresh_auth(scope), expected, "{scope:?}");
    }
}

#[tokio::test]
async fn session_cookie_is_rejected_on_machine_routes() {
    let (_db, router) = session_fixture(false).await;
    for path in [
        "/api/v1/machine/ci-results",
        "/api/v1/webhooks/github",
        "/api/v1/agent/attempts/00000000-0000-0000-0000-000000000001/heartbeat",
    ] {
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(path)
                    .header("host", "olympus.example.com")
                    .header("origin", "https://olympus.example.com")
                    .header("x-csrf-token", "csrf-fixture")
                    .header("cookie", "olympus_session=test-session-token")
                    .header("content-type", "application/json")
                    .body(Body::from("{}"))
                    .expect("test fixture must be valid"),
            )
            .await
            .expect("test fixture must be valid");
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path}");
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("test fixture must be valid");
        let body: serde_json::Value =
            serde_json::from_slice(&bytes).expect("test fixture must be valid");
        assert_eq!(
            body["error"]["code"], "machine_credential_required",
            "{path}"
        );
    }
}

#[tokio::test]
async fn cross_project_run_read_is_denied() {
    use olympus_domain::{domain::actor::Actor, ids::MemberId};
    use olympus_postgres::workflow::seed::create_project_with_default_workflow;
    use olympus_testkit::{fixtures::insert_task, new_id};
    let (db, router) = session_fixture(false).await;
    let actor = Actor::Owner(MemberId(new_id()));
    let a = create_project_with_default_workflow(&db.app, &SystemClock, "cross-a", "A", &actor)
        .await
        .expect("test fixture must be valid");
    let b = create_project_with_default_workflow(&db.app, &SystemClock, "cross-b", "B", &actor)
        .await
        .expect("test fixture must be valid");
    let task = insert_task(&db, b, "CROSS-1", "Task").await;
    let body = serde_json::json!({"task_id":task.id.to_string(),"expected_task_revision":1,"source_revision":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","role_policy":{"schema_version":1,"roles":{}},"budget":{"schema_version":1,"max_wall_clock_ms":7200000,"max_attempts_per_step":3,"max_cost_usd_micros":null},"route":{"schema_version":1,"kind":"production_only","targets":["production"]}});
    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/projects/{b}/runs"))
                .header("host", "olympus.example.com")
                .header("origin", "https://olympus.example.com")
                .header("x-csrf-token", "csrf-fixture")
                .header("cookie", "olympus_session=test-session-token")
                .header("idempotency-key", "cross-test")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .expect("test fixture must be valid"),
        )
        .await
        .expect("test fixture must be valid");
    assert_eq!(
        response.status(),
        StatusCode::CREATED,
        "owner start control"
    );
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("test fixture must be valid");
    let result: serde_json::Value =
        serde_json::from_slice(&bytes).expect("test fixture must be valid");
    let run = result["run"]["id"]
        .as_str()
        .expect("test fixture must be valid");
    sqlx::query("INSERT INTO member (id, issuer, subject, display_name, role) VALUES ('00000000-0000-0000-0000-000000000003', 'https://issuer.example', 'observer', 'Observer', 'observer')")
        .execute(&db.app).await.expect("test fixture must be valid");
    sqlx::query("INSERT INTO project_grant (member_id, project_id) VALUES ('00000000-0000-0000-0000-000000000003', $1)").bind(a.as_uuid()).execute(&db.app).await.expect("test fixture must be valid");
    sqlx::query("UPDATE session SET member_id = '00000000-0000-0000-0000-000000000003'")
        .execute(&db.app)
        .await
        .expect("test fixture must be valid");
    for (project, code) in [(b, "project_not_found"), (a, "run_not_found")] {
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/v1/projects/{project}/runs/{run}"))
                    .header("host", "olympus.example.com")
                    .header("cookie", "olympus_session=test-session-token")
                    .body(Body::empty())
                    .expect("test fixture must be valid"),
            )
            .await
            .expect("test fixture must be valid");
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("test fixture must be valid");
        let result: serde_json::Value =
            serde_json::from_slice(&bytes).expect("test fixture must be valid");
        assert_eq!(result["error"]["code"], code);
    }
}

#[tokio::test]
async fn observer_cannot_start_run_or_decide() {
    let (db, router) = session_fixture(false).await;
    sqlx::query("INSERT INTO member (id, issuer, subject, display_name, role) VALUES ('00000000-0000-0000-0000-000000000003', 'https://issuer.example', 'observer', 'Observer', 'observer')")
        .execute(&db.app).await.expect("test fixture must be valid");
    sqlx::query("UPDATE session SET member_id = '00000000-0000-0000-0000-000000000003'")
        .execute(&db.app)
        .await
        .expect("test fixture must be valid");
    for path in [
        "/api/v1/projects/00000000-0000-0000-0000-000000000004/runs",
        "/api/v1/projects/00000000-0000-0000-0000-000000000004/runs/00000000-0000-0000-0000-000000000005/steps/approval/decision",
    ] {
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(path)
                    .header("host", "olympus.example.com")
                    .header("origin", "https://olympus.example.com")
                    .header("x-csrf-token", "csrf-fixture")
                    .header("cookie", "olympus_session=test-session-token")
                    .header("content-type", "application/json")
                    .header("idempotency-key", "observer-test")
                    .body(Body::from("{}"))
                    .expect("test fixture must be valid"),
            )
            .await
            .expect("test fixture must be valid");
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path}");
    }
}

#[tokio::test]
async fn production_approval_requires_fresh_auth() {
    use olympus_domain::{domain::actor::Actor, ids::MemberId};
    use olympus_postgres::workflow::seed::create_project_with_default_workflow;
    use olympus_testkit::{fixtures::insert_task, new_id};
    let (db, router) = session_fixture(false).await;
    let project = create_project_with_default_workflow(
        &db.app,
        &SystemClock,
        "freshness",
        "Freshness",
        &Actor::Owner(MemberId(new_id())),
    )
    .await
    .expect("test fixture must be valid");
    let task = insert_task(&db, project, "FRESH-1", "Task").await;
    let body = serde_json::json!({"task_id":task.id.to_string(),"expected_task_revision":1,"source_revision":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","role_policy":{"schema_version":1,"roles":{}},"budget":{"schema_version":1,"max_wall_clock_ms":7200000,"max_attempts_per_step":3,"max_cost_usd_micros":null},"route":{"schema_version":1,"kind":"production_only","targets":["production"]}});
    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/projects/{project}/runs"))
                .header("host", "olympus.example.com")
                .header("origin", "https://olympus.example.com")
                .header("x-csrf-token", "csrf-fixture")
                .header("cookie", "olympus_session=test-session-token")
                .header("idempotency-key", "fresh-test")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .expect("test fixture must be valid"),
        )
        .await
        .expect("test fixture must be valid");
    assert_eq!(response.status(), StatusCode::CREATED);
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("test fixture must be valid");
    let result: serde_json::Value =
        serde_json::from_slice(&bytes).expect("test fixture must be valid");
    let run = result["run"]["id"]
        .as_str()
        .expect("test fixture must be valid");
    for subject in [
        serde_json::json!(null),
        serde_json::json!("bad"),
        serde_json::json!([]),
    ] {
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!(
                        "/api/v1/projects/{project}/runs/{run}/steps/approval/decision"
                    ))
                    .header("host", "olympus.example.com")
                    .header("origin", "https://olympus.example.com")
                    .header("x-csrf-token", "csrf-fixture")
                    .header("cookie", "olympus_session=test-session-token")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({"decision":"approved", "subject":subject}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "subject must be an object"
        );
    }
    for (age, expected) in [
        (-120, StatusCode::UNAUTHORIZED),
        (601, StatusCode::UNAUTHORIZED),
        (599, StatusCode::OK),
    ] {
        sqlx::query("UPDATE session SET auth_time = now() - ($1 * interval '1 second')")
            .bind(age)
            .execute(&db.app)
            .await
            .expect("test fixture must be valid");
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!(
                        "/api/v1/projects/{project}/runs/{run}/steps/approval/decision"
                    ))
                    .header("host", "olympus.example.com")
                    .header("origin", "https://olympus.example.com")
                    .header("x-csrf-token", "csrf-fixture")
                    .header("cookie", "olympus_session=test-session-token")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"decision":"approved","subject":{},"comment":"ok"}"#,
                    ))
                    .expect("test fixture must be valid"),
            )
            .await
            .expect("test fixture must be valid");
        assert_eq!(response.status(), expected, "age {age}");
        if age == 601 || age == -120 {
            let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .expect("test fixture must be valid");
            let result: serde_json::Value =
                serde_json::from_slice(&bytes).expect("test fixture must be valid");
            assert_eq!(result["error"]["code"], "reauth_required");
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM signal WHERE run_id=$1")
                .bind(
                    run.parse::<uuid::Uuid>()
                        .expect("test fixture must be valid"),
                )
                .fetch_one(&db.app)
                .await
                .expect("test fixture must be valid");
            assert_eq!(count, 0);
        }
    }
}

#[tokio::test]
async fn rollback_approval_rejects_future_auth_time() {
    use olympus_domain::{domain::actor::Actor, ids::MemberId};
    use olympus_postgres::workflow::seed::create_project_with_default_workflow;
    use olympus_testkit::{fixtures::insert_task, new_id};
    let (db, router) = session_fixture(false).await;
    let project = create_project_with_default_workflow(
        &db.app,
        &SystemClock,
        "freshness",
        "Freshness",
        &Actor::Owner(MemberId(new_id())),
    )
    .await
    .expect("test fixture must be valid");
    let task = insert_task(&db, project, "FRESH-1", "Task").await;
    let body = serde_json::json!({"task_id":task.id.to_string(),"expected_task_revision":1,"source_revision":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","role_policy":{"schema_version":1,"roles":{}},"budget":{"schema_version":1,"max_wall_clock_ms":7200000,"max_attempts_per_step":3,"max_cost_usd_micros":null},"route":{"schema_version":1,"kind":"production_only","targets":["production"]}});
    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/projects/{project}/runs"))
                .header("host", "olympus.example.com")
                .header("origin", "https://olympus.example.com")
                .header("x-csrf-token", "csrf-fixture")
                .header("cookie", "olympus_session=test-session-token")
                .header("idempotency-key", "fresh-test")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .expect("test fixture must be valid"),
        )
        .await
        .expect("test fixture must be valid");
    assert_eq!(response.status(), StatusCode::CREATED);
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("test fixture must be valid");
    let result: serde_json::Value =
        serde_json::from_slice(&bytes).expect("test fixture must be valid");
    let run = result["run"]["id"]
        .as_str()
        .expect("test fixture must be valid");
    let run_id = run.parse::<uuid::Uuid>().unwrap();
    let mut graph: serde_json::Value = sqlx::query_scalar("SELECT w.graph FROM olympus.run r JOIN olympus.workflow_revision w ON w.id=r.workflow_revision_id WHERE r.id=$1").bind(run_id).fetch_one(&db.admin).await.unwrap();
    let nodes = graph["nodes"].as_array_mut().unwrap();
    let node = nodes
        .iter_mut()
        .find(|node| node["key"] == "approval")
        .unwrap();
    node["config"]["approval_scope"] = serde_json::json!("rollback");
    let revision = uuid::Uuid::now_v7();
    sqlx::query("INSERT INTO olympus.workflow_revision (id, project_id, workflow_key, revision, schema_version, graph, graph_sha256, published_by, published_at) SELECT $1, project_id, workflow_key, revision + 100, schema_version, $2, graph_sha256, published_by, published_at FROM olympus.workflow_revision WHERE id=(SELECT workflow_revision_id FROM olympus.run WHERE id=$3)").bind(revision).bind(graph).bind(run_id).execute(&db.admin).await.unwrap();
    sqlx::query("UPDATE olympus.run SET workflow_revision_id=$1 WHERE id=$2")
        .bind(revision)
        .bind(run_id)
        .execute(&db.admin)
        .await
        .unwrap();
    for (age, expected) in [
        (-120, StatusCode::UNAUTHORIZED),
        (601, StatusCode::UNAUTHORIZED),
        (599, StatusCode::OK),
    ] {
        sqlx::query("UPDATE session SET auth_time = now() - ($1 * interval '1 second')")
            .bind(age)
            .execute(&db.app)
            .await
            .expect("test fixture must be valid");
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!(
                        "/api/v1/projects/{project}/runs/{run}/steps/approval/decision"
                    ))
                    .header("host", "olympus.example.com")
                    .header("origin", "https://olympus.example.com")
                    .header("x-csrf-token", "csrf-fixture")
                    .header("cookie", "olympus_session=test-session-token")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"decision":"approved","subject":{},"comment":"ok"}"#,
                    ))
                    .expect("test fixture must be valid"),
            )
            .await
            .expect("test fixture must be valid");
        assert_eq!(response.status(), expected, "age {age}");
        if age == 601 || age == -120 {
            let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .expect("test fixture must be valid");
            let result: serde_json::Value =
                serde_json::from_slice(&bytes).expect("test fixture must be valid");
            assert_eq!(result["error"]["code"], "reauth_required");
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM signal WHERE run_id=$1")
                .bind(
                    run.parse::<uuid::Uuid>()
                        .expect("test fixture must be valid"),
                )
                .fetch_one(&db.app)
                .await
                .expect("test fixture must be valid");
            assert_eq!(count, 0);
        }
    }
}

#[tokio::test]
async fn non_production_approval_allows_stale_auth() {
    use olympus_domain::{domain::actor::Actor, ids::MemberId};
    use olympus_postgres::workflow::seed::create_project_with_default_workflow;
    use olympus_testkit::{fixtures::insert_task, new_id};
    let (db, router) = session_fixture(false).await;
    let project = create_project_with_default_workflow(
        &db.app,
        &SystemClock,
        "freshness",
        "Freshness",
        &Actor::Owner(MemberId(new_id())),
    )
    .await
    .expect("test fixture must be valid");
    let task = insert_task(&db, project, "FRESH-1", "Task").await;
    let body = serde_json::json!({"task_id":task.id.to_string(),"expected_task_revision":1,"source_revision":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","role_policy":{"schema_version":1,"roles":{}},"budget":{"schema_version":1,"max_wall_clock_ms":7200000,"max_attempts_per_step":3,"max_cost_usd_micros":null},"route":{"schema_version":1,"kind":"production_only","targets":["production"]}});
    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/projects/{project}/runs"))
                .header("host", "olympus.example.com")
                .header("origin", "https://olympus.example.com")
                .header("x-csrf-token", "csrf-fixture")
                .header("cookie", "olympus_session=test-session-token")
                .header("idempotency-key", "fresh-test")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .expect("test fixture must be valid"),
        )
        .await
        .expect("test fixture must be valid");
    assert_eq!(response.status(), StatusCode::CREATED);
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("test fixture must be valid");
    let result: serde_json::Value =
        serde_json::from_slice(&bytes).expect("test fixture must be valid");
    let run = result["run"]["id"]
        .as_str()
        .expect("test fixture must be valid");
    let run_id = run.parse::<uuid::Uuid>().unwrap();
    let mut graph: serde_json::Value = sqlx::query_scalar("SELECT w.graph FROM olympus.run r JOIN olympus.workflow_revision w ON w.id=r.workflow_revision_id WHERE r.id=$1").bind(run_id).fetch_one(&db.admin).await.unwrap();
    let nodes = graph["nodes"].as_array_mut().unwrap();
    let node = nodes
        .iter_mut()
        .find(|node| node["key"] == "approval")
        .unwrap();
    node["config"]["approval_scope"] = serde_json::json!("staging");
    let revision = uuid::Uuid::now_v7();
    sqlx::query("INSERT INTO olympus.workflow_revision (id, project_id, workflow_key, revision, schema_version, graph, graph_sha256, published_by, published_at) SELECT $1, project_id, workflow_key, revision + 100, schema_version, $2, graph_sha256, published_by, published_at FROM olympus.workflow_revision WHERE id=(SELECT workflow_revision_id FROM olympus.run WHERE id=$3)").bind(revision).bind(graph).bind(run_id).execute(&db.admin).await.unwrap();
    sqlx::query("UPDATE olympus.run SET workflow_revision_id=$1 WHERE id=$2")
        .bind(revision)
        .bind(run_id)
        .execute(&db.admin)
        .await
        .unwrap();
    for (age, expected) in [(601, StatusCode::OK)] {
        sqlx::query("UPDATE session SET auth_time = now() - ($1 * interval '1 second')")
            .bind(age)
            .execute(&db.app)
            .await
            .expect("test fixture must be valid");
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!(
                        "/api/v1/projects/{project}/runs/{run}/steps/approval/decision"
                    ))
                    .header("host", "olympus.example.com")
                    .header("origin", "https://olympus.example.com")
                    .header("x-csrf-token", "csrf-fixture")
                    .header("cookie", "olympus_session=test-session-token")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"decision":"approved","subject":{},"comment":"ok"}"#,
                    ))
                    .expect("test fixture must be valid"),
            )
            .await
            .expect("test fixture must be valid");
        assert_eq!(response.status(), expected, "age {age}");
        if expected == StatusCode::UNAUTHORIZED {
            let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .expect("test fixture must be valid");
            let result: serde_json::Value =
                serde_json::from_slice(&bytes).expect("test fixture must be valid");
            assert_eq!(result["error"]["code"], "reauth_required");
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM signal WHERE run_id=$1")
                .bind(
                    run.parse::<uuid::Uuid>()
                        .expect("test fixture must be valid"),
                )
                .fetch_one(&db.app)
                .await
                .expect("test fixture must be valid");
            assert_eq!(count, 0);
        }
    }
}

#[tokio::test]
async fn webhook_signature_and_delivery_replay_are_enforced() {
    use olympus_api::{app::build_router_with_auth, auth::config::AuthConfig};
    let db = TestDb::fresh().await;
    let config = AuthConfig::from_lookup(|key| match key {
        "OLYMPUS_ENV" => Some("development".into()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
        "OLYMPUS_PUBLIC_ORIGIN" => Some("https://olympus.example.com".into()),
        "OLYMPUS_GITHUB_WEBHOOK_SECRET" => Some("test-webhook-secret".into()),
        _ => None,
    })
    .expect("test fixture must be valid");
    let router =
        build_router_with_auth(AppState::new(db.app.clone(), Arc::new(SystemClock)), config);
    let send = |signature: &'static str, delivery: &'static str, payload: &'static str| {
        let router = router.clone();
        async move {
            router
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/api/v1/webhooks/github")
                        .header("host", "olympus.example.com")
                        .header("x-github-delivery", delivery)
                        .header("x-github-event", "pull_request")
                        .header("x-hub-signature-256", signature)
                        .body(Body::from(payload))
                        .expect("test fixture must be valid"),
                )
                .await
                .expect("test fixture must be valid")
        }
    };
    const SIG: &str = "sha256=805905938d918257d9a85bbcd78cc5dd600f6c706ebbc24f87e8c913585d6ea7";
    assert_eq!(
        send(SIG, "one", r#"{"action":"opened"}"#).await.status(),
        StatusCode::ACCEPTED
    );
    let duplicate = send(SIG, "one", r#"{"action":"opened"}"#).await;
    assert_eq!(duplicate.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(duplicate.into_body(), usize::MAX)
        .await
        .expect("test fixture must be valid");
    let body: serde_json::Value =
        serde_json::from_slice(&bytes).expect("test fixture must be valid");
    assert_eq!(body["status"], "duplicate");
    assert_eq!(
        send(SIG, "two", "{ \"action\": \"opened\" }")
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    use hmac::{Hmac, KeyInit, Mac};
    use sha2::Sha256;
    let mut payload = br#"{"action":"opened"}"#.to_vec();
    payload.resize(1_048_576, b' ');
    let mut mac = Hmac::<Sha256>::new_from_slice(b"test-webhook-secret").expect("valid HMAC key");
    mac.update(&payload);
    let signature = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));
    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/webhooks/github")
                .header("host", "olympus.example.com")
                .header("x-github-delivery", "at-limit")
                .header("x-github-event", "pull_request")
                .header("x-hub-signature-256", signature)
                .body(Body::from(payload))
                .expect("webhook request"),
        )
        .await
        .expect("webhook response");
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM webhook_delivery")
        .fetch_one(&db.app)
        .await
        .expect("test fixture must be valid");
    assert_eq!(count, 2);
}

#[tokio::test]
async fn github_oidc_pins_repository_ref_workflow_and_environment() {
    use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
    use olympus_api::{app::build_router_with_auth, auth::config::AuthConfig};
    use olympus_domain::{domain::actor::Actor, ids::MemberId};
    use olympus_postgres::workflow::seed::create_project_with_default_workflow;
    use olympus_testkit::{fixtures::insert_task, new_id};
    let (db, router) = session_fixture(false).await;
    let project = create_project_with_default_workflow(
        &db.app,
        &SystemClock,
        "freshness",
        "Freshness",
        &Actor::Owner(MemberId(new_id())),
    )
    .await
    .expect("test fixture must be valid");
    let task = insert_task(&db, project, "FRESH-1", "Task").await;
    let body = serde_json::json!({"task_id":task.id.to_string(),"expected_task_revision":1,"source_revision":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","role_policy":{"schema_version":1,"roles":{}},"budget":{"schema_version":1,"max_wall_clock_ms":7200000,"max_attempts_per_step":3,"max_cost_usd_micros":null},"route":{"schema_version":1,"kind":"production_only","targets":["production"]}});
    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/projects/{project}/runs"))
                .header("host", "olympus.example.com")
                .header("origin", "https://olympus.example.com")
                .header("x-csrf-token", "csrf-fixture")
                .header("cookie", "olympus_session=test-session-token")
                .header("idempotency-key", "fresh-test")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .expect("test fixture must be valid"),
        )
        .await
        .expect("test fixture must be valid");
    assert_eq!(response.status(), StatusCode::CREATED);
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("test fixture must be valid");
    let result: serde_json::Value =
        serde_json::from_slice(&bytes).expect("test fixture must be valid");
    let run = result["run"]["id"]
        .as_str()
        .expect("test fixture must be valid");
    let run_id = run.parse::<uuid::Uuid>().unwrap();
    let mut graph: serde_json::Value = sqlx::query_scalar("SELECT w.graph FROM olympus.run r JOIN olympus.workflow_revision w ON w.id=r.workflow_revision_id WHERE r.id=$1").bind(run_id).fetch_one(&db.admin).await.unwrap();
    let node = graph["nodes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|node| node["key"] == "ci")
        .unwrap();
    node["kind"] = serde_json::json!("wait");
    node["config"] = serde_json::json!({"correlation_id":"ci", "timeout_ms":60000});
    let revision = uuid::Uuid::now_v7();
    sqlx::query("INSERT INTO olympus.workflow_revision (id,project_id,workflow_key,revision,schema_version,graph,graph_sha256,published_by,published_at) SELECT $1,project_id,workflow_key,revision+100,schema_version,$2,graph_sha256,published_by,published_at FROM olympus.workflow_revision WHERE id=(SELECT workflow_revision_id FROM olympus.run WHERE id=$3)").bind(revision).bind(graph).bind(run_id).execute(&db.admin).await.unwrap();
    sqlx::query("UPDATE olympus.run SET workflow_revision_id=$1 WHERE id=$2")
        .bind(revision)
        .bind(run_id)
        .execute(&db.admin)
        .await
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind fake issuer");
    let issuer = format!("http://{}", listener.local_addr().expect("address"));
    let jwks = serde_json::json!({"keys":[{"kty":"RSA","kid":"fixture-key","use":"sig","alg":"RS256","n":FAKE_RSA_MODULUS,"e":"AQAB"}]});
    let server = axum::Router::new().route(
        "/jwks",
        axum::routing::get(move || {
            let jwks = jwks.clone();
            async move { axum::Json(jwks) }
        }),
    );
    let handle =
        tokio::spawn(async move { axum::serve(listener, server).await.expect("fake server") });
    let pins = serde_json::json!([{"repository":"org/repo","git_ref":"refs/heads/main","workflow":"org/repo/.github/workflows/ci.yml@refs/heads/main","environment":"production","project_id":project.to_string()}, {"repository":"org/other","git_ref":"refs/heads/main","workflow":"org/repo/.github/workflows/ci.yml@refs/heads/main","environment":"production","project_id":project.to_string()}]).to_string();
    let config = AuthConfig::from_lookup(|key| match key {
        "OLYMPUS_ENV" => Some("development".into()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
        "OLYMPUS_GITHUB_OIDC_ISSUER" => Some(issuer.clone()),
        "OLYMPUS_GITHUB_OIDC_AUDIENCE" => Some("olympus-ci".into()),
        "OLYMPUS_GITHUB_OIDC_JWKS_URL" => Some(format!("{issuer}/jwks")),
        "OLYMPUS_GITHUB_PINS" => Some(pins.clone()),
        _ => None,
    })
    .expect("configuration");
    let router =
        build_router_with_auth(AppState::new(db.app.clone(), Arc::new(SystemClock)), config);
    for case in [
        "valid",
        "repository",
        "ref",
        "workflow",
        "environment",
        "audience",
        "expired",
    ] {
        let now = chrono::Utc::now().timestamp();
        let claims = serde_json::json!({"iss":issuer,"aud":if case=="audience" {"wrong"} else {"olympus-ci"},
            "exp":if case=="expired" {now-120} else {now+300},"iat":now,"sub":"job",
            "repository":if case=="repository" {"other/repo"} else {"org/repo"},
            "ref":if case=="ref" {"refs/heads/other"} else {"refs/heads/main"},
            "job_workflow_ref":if case=="workflow" {"other/workflow"} else {"org/repo/.github/workflows/ci.yml@refs/heads/main"},
            "environment":if case=="environment" {"staging"} else {"production"}});
        let mut header = Header::new(Algorithm::RS256);
        header.kid = Some("fixture-key".into());
        let token = encode(
            &header,
            &claims,
            &EncodingKey::from_rsa_pem(FAKE_RSA_PRIVATE_KEY.as_bytes()).expect("fake key"),
        )
        .expect("signed token");
        let mut request_body =
            serde_json::json!({"run_id":run,"node_key":"ci","correlation_id":"ci","payload":{}})
                .to_string()
                .into_bytes();
        if case == "valid" {
            request_body.resize(65_536, b' ');
        }
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/machine/ci-results")
                    .header("host", "olympus.example.com")
                    .header("authorization", format!("Bearer {token}"))
                    .header("content-type", "application/json")
                    .body(Body::from(request_body))
                    .expect("request"),
            )
            .await
            .expect("response");
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        let value: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON response");
        if case == "valid" {
            assert_eq!(status, StatusCode::ACCEPTED);
            assert!(value["signal_id"].is_string());
            let send = |bearer: String| {
                router.clone().oneshot(Request::builder().method("POST").uri("/api/v1/machine/ci-results").header("host", "olympus.example.com").header("authorization", format!("Bearer {bearer}")).body(Body::from(serde_json::json!({"run_id":run,"node_key":"ci","correlation_id":"ci","payload":{}}).to_string())).unwrap())
            };
            for _ in 0..9 {
                assert_eq!(send(token.clone()).await.unwrap().status(), StatusCode::OK);
            }
            let limited = send(token.clone()).await.unwrap();
            assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
            assert!(limited.headers().get("retry-after").is_some());
            let mut other_claims = claims.clone();
            other_claims["repository"] = serde_json::json!("org/other");
            let other = encode(
                &header,
                &other_claims,
                &EncodingKey::from_rsa_pem(FAKE_RSA_PRIVATE_KEY.as_bytes()).unwrap(),
            )
            .unwrap();
            assert_eq!(send(other).await.unwrap().status(), StatusCode::OK);
        } else {
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{case}");
        }
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM signal WHERE run_id=$1")
        .bind(run_id)
        .fetch_one(&db.app)
        .await
        .unwrap();
    assert_eq!(count, 1, "invalid identities must not record signals");
    handle.abort();
}

#[tokio::test]
async fn expired_agent_token_and_other_attempt_are_rejected() {
    use olympus_api::{
        app::build_router_with_auth,
        auth::{config::AuthConfig, machine::agent_token::mint_agent_token},
    };
    use olympus_domain::ids::AttemptId;
    use olympus_testkit::new_id;
    let (db, _) = session_fixture(false).await;
    let key = [42_u8; 32];
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let encoded = STANDARD.encode(key);
    let config = AuthConfig::from_lookup(|name| match name {
        "OLYMPUS_ENV" => Some("development".into()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
        "OLYMPUS_AGENT_TOKEN_KEY" => Some(encoded.clone()),
        _ => None,
    })
    .expect("configuration");
    let router =
        build_router_with_auth(AppState::new(db.app.clone(), Arc::new(SystemClock)), config);
    let attempt = AttemptId(new_id());
    let other = AttemptId(new_id());
    for (path_attempt, expires) in [
        (attempt, chrono::Utc::now() - chrono::Duration::minutes(2)),
        (other, chrono::Utc::now() + chrono::Duration::minutes(5)),
    ] {
        let token = mint_agent_token(&key, attempt, 1, expires);
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/api/v1/agent/attempts/{path_attempt}/heartbeat"))
                    .header("host", "olympus.example.com")
                    .header("authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
}

#[tokio::test]
async fn access_token_wrong_audience_is_rejected() {
    use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
    use olympus_api::{app::build_router_with_auth, auth::config::AuthConfig};
    let (db, _) = session_fixture(false).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind fake issuer");
    let issuer = "https://access.example";
    let fixture_jwks = format!("http://{}/jwks", listener.local_addr().expect("address"));
    let jwks = serde_json::json!({"keys":[{"kty":"RSA","kid":"fixture-key","use":"sig","alg":"RS256","n":FAKE_RSA_MODULUS,"e":"AQAB"}]});
    let server = axum::Router::new().route(
        "/jwks",
        axum::routing::get(move || {
            let jwks = jwks.clone();
            async move { axum::Json(jwks) }
        }),
    );
    let handle =
        tokio::spawn(async move { axum::serve(listener, server).await.expect("fake server") });
    let mut config = AuthConfig::from_lookup(|key| match key {
        "OLYMPUS_ENV" => Some("production".into()),
        "OLYMPUS_WEBHOOK_INGRESS_ATTESTATION" => {
            Some("authenticated-source-and-protected-headers".into())
        }
        "OLYMPUS_TRUSTED_PROXY_CIDRS" => Some("127.0.0.1/32".into()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
        "OLYMPUS_PUBLIC_ORIGIN" => Some("https://olympus.example.com".into()),
        "OLYMPUS_OIDC_CLIENT_ID" => Some("olympus".into()),
        "OLYMPUS_OIDC_CLIENT_SECRET" => Some("fake-secret".into()),
        "OLYMPUS_CF_ACCESS_AUD" => Some("expected".into()),
        "OLYMPUS_CF_ACCESS_ISSUER" => Some(issuer.into()),
        "OLYMPUS_CF_ACCESS_JWKS_URL" => Some("https://access.example/jwks".into()),
        "OLYMPUS_OIDC_ISSUER"
        | "OLYMPUS_OIDC_AUTHORIZE_URL"
        | "OLYMPUS_OIDC_TOKEN_URL"
        | "OLYMPUS_OIDC_JWKS_URL" => Some("https://identity.example/test".into()),
        _ => None,
    })
    .expect("configuration");
    // Replace only the endpoint after production configuration validation so the
    // signed-token fixture can use its in-process HTTP server.
    config.cf_access_jwks_url = Some(fixture_jwks);
    let router =
        build_router_with_auth(AppState::new(db.app.clone(), Arc::new(SystemClock)), config);
    for (audience, expected) in [
        ("expected", "unauthenticated"),
        ("other", "access_token_required"),
    ] {
        let now = chrono::Utc::now().timestamp();
        let claims = serde_json::json!({"iss":issuer,"aud":[audience],"sub":"person", "iat":now,"exp":now+300});
        let mut header = Header::new(Algorithm::RS256);
        header.kid = Some("fixture-key".into());
        let token = encode(
            &header,
            &claims,
            &EncodingKey::from_rsa_pem(FAKE_RSA_PRIVATE_KEY.as_bytes()).expect("fake key"),
        )
        .expect("signed token");
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/auth/session")
                    .header("host", "olympus.example.com")
                    .header("cf-access-jwt-assertion", token)
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        let value: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON response");
        assert_eq!(value["error"]["code"], expected, "audience {audience}");
    }
    handle.abort();
}

#[tokio::test]
async fn pending_identity_cannot_read_project_run() {
    let (db, router) = session_fixture(false).await;
    sqlx::query("UPDATE session SET member_id = NULL, pending_issuer = 'https://issuer.example', pending_subject = 'pending'")
        .execute(&db.app).await.expect("pending identity");
    let response = router.oneshot(Request::builder()
        .uri("/api/v1/projects/00000000-0000-0000-0000-000000000004/runs/00000000-0000-0000-0000-000000000005")
        .header("host", "olympus.example.com")
        .header("cookie", "olympus_session=test-session-token")
        .body(Body::empty()).expect("request")).await.expect("response");
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    let json: serde_json::Value = serde_json::from_slice(&body).expect("JSON");
    assert_eq!(json["error"]["code"], "no_membership");
}

#[tokio::test]
async fn public_router_rejects_unauthenticated_project_run_read() {
    let db = TestDb::fresh().await;
    let router =
        olympus_api::app::build_router(AppState::new(db.app.clone(), Arc::new(SystemClock)));
    let response = router.oneshot(Request::builder()
        .uri("/api/v1/projects/00000000-0000-0000-0000-000000000004/runs/00000000-0000-0000-0000-000000000005")
        .header("host", "olympus.example.com")
        .body(Body::empty()).expect("request")).await.expect("response");
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn public_router_rejects_injected_actor_on_run_mutation() {
    use olympus_domain::{domain::actor::Actor, ids::MemberId};
    use olympus_postgres::workflow::seed::create_project_with_default_workflow;
    use olympus_testkit::{fixtures::insert_task, new_id};
    let db = TestDb::fresh().await;
    let actor = Actor::Owner(MemberId(new_id()));
    let project = create_project_with_default_workflow(
        &db.app,
        &SystemClock,
        "injection",
        "Injection",
        &actor,
    )
    .await
    .expect("project");
    let task = insert_task(&db, project, "INJECT-1", "Task").await;
    let body = serde_json::json!({"task_id":task.id.to_string(),"expected_task_revision":1,"source_revision":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","role_policy":{"schema_version":1,"roles":{}},"budget":{"schema_version":1,"max_wall_clock_ms":7200000,"max_attempts_per_step":3,"max_cost_usd_micros":null},"route":{"schema_version":1,"kind":"production_only","targets":["production"]}});
    let router =
        olympus_api::app::build_router(AppState::new(db.app.clone(), Arc::new(SystemClock)));
    let mut request = Request::builder()
        .method("POST")
        .uri(format!("/api/v1/projects/{project}/runs"))
        .header("host", "olympus.example.com")
        .header("idempotency-key", "injected-actor")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .expect("request");
    request.extensions_mut().insert(actor);
    let response = router.oneshot(request).await.expect("response");
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let runs: i64 = sqlx::query_scalar("SELECT count(*) FROM run")
        .fetch_one(&db.app)
        .await
        .expect("run count");
    assert_eq!(runs, 0);
}

mod auth_resilience_regressions {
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
        let cached =
            tokio::time::timeout(Duration::from_millis(500), jwks::key(&url, "known")).await;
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
}

mod token_bucket_capacity_regressions {
    use olympus_api::auth::limits::TokenBucket;

    #[test]
    fn full_bucket_rejects_new_keys_and_preserves_existing_rate_state() {
        let bucket = TokenBucket::with_capacity(2);
        assert!(bucket.consume("first", 0.0, 1.0).is_ok());
        assert!(bucket.consume("second", 0.0, 2.0).is_ok());
        assert!(bucket.consume("third", 0.0, 1.0).is_err());
        assert!(bucket.consume("first", 0.0, 1.0).is_err());
        assert!(bucket.consume("second", 0.0, 2.0).is_ok());
        assert!(bucket.consume("second", 0.0, 2.0).is_err());
        assert!(bucket.consume("third", 0.0, 1.0).is_err());
    }
}

#[tokio::test]
async fn blank_webhook_secret_fails_closed() {
    use hmac::{Hmac, KeyInit, Mac};
    use olympus_api::{app::build_router_with_auth, auth::config::AuthConfig};
    use sha2::Sha256;

    let db = TestDb::fresh().await;
    for secret in ["", "   "] {
        let config = AuthConfig::from_lookup(|key| match key {
            "OLYMPUS_ENV" => Some("development".into()),
            "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
            "OLYMPUS_GITHUB_WEBHOOK_SECRET" => Some(secret.into()),
            _ => None,
        });
        let Ok(config) = config else { continue };
        let router =
            build_router_with_auth(AppState::new(db.app.clone(), Arc::new(SystemClock)), config);
        let payload = b"{}";
        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(payload);
        let signature = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));
        let response = router
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/webhooks/github")
                    .header("host", "olympus.example.com")
                    .header("x-github-delivery", format!("blank-{}", secret.len()))
                    .header("x-github-event", "push")
                    .header("x-hub-signature-256", signature)
                    .body(Body::from(payload.as_slice()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::UNAUTHORIZED,
            "blank secret must fail closed"
        );
    }
}

#[tokio::test]
async fn normal_login_requests_auth_time_claim() {
    use olympus_api::{app::build_router_with_auth, auth::config::AuthConfig};
    let db = TestDb::fresh().await;
    let config = AuthConfig::from_lookup(|key| match key {
        "OLYMPUS_ENV" => Some("development".into()),
        "OLYMPUS_PUBLIC_ORIGIN" => Some("https://olympus.example.com".into()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
        "OLYMPUS_OIDC_CLIENT_ID" => Some("olympus".into()),
        "OLYMPUS_OIDC_AUTHORIZE_URL" => Some("https://id.example/authorize".into()),
        _ => None,
    })
    .unwrap();
    let router =
        build_router_with_auth(AppState::new(db.app.clone(), Arc::new(SystemClock)), config);
    let response = router
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/login")
                .header("host", "olympus.example.com")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FOUND);
    let location = response
        .headers()
        .get("location")
        .unwrap()
        .to_str()
        .unwrap();
    let url = url::Url::parse(location).unwrap();
    let claims = url
        .query_pairs()
        .find(|(key, _)| key == "claims")
        .map(|(_, value)| value.into_owned())
        .expect("authorization request must include claims parameter");
    let claims: serde_json::Value = serde_json::from_str(&claims).unwrap();
    assert!(
        claims["id_token"].get("auth_time").is_some(),
        "ID token auth_time must be requested"
    );
}

#[test]
fn production_config_rejects_non_https_identity_urls() {
    use olympus_api::auth::config::AuthConfig;
    for insecure_key in [
        "OLYMPUS_PUBLIC_ORIGIN",
        "OLYMPUS_OIDC_ISSUER",
        "OLYMPUS_OIDC_AUTHORIZE_URL",
        "OLYMPUS_OIDC_TOKEN_URL",
        "OLYMPUS_OIDC_JWKS_URL",
        "OLYMPUS_CF_ACCESS_ISSUER",
        "OLYMPUS_CF_ACCESS_JWKS_URL",
        "OLYMPUS_GITHUB_OIDC_ISSUER",
        "OLYMPUS_GITHUB_OIDC_JWKS_URL",
    ] {
        let config = AuthConfig::from_lookup(|key| {
            if key == insecure_key {
                return Some("http://identity.example/path".into());
            }
            match key {
                "OLYMPUS_ENV" => Some("production".into()),
                "OLYMPUS_WEBHOOK_INGRESS_ATTESTATION" => {
                    Some("authenticated-source-and-protected-headers".into())
                }
                "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
                "OLYMPUS_TRUSTED_PROXY_CIDRS" => Some("127.0.0.1/32".into()),
                "OLYMPUS_OIDC_CLIENT_ID"
                | "OLYMPUS_OIDC_CLIENT_SECRET"
                | "OLYMPUS_CF_ACCESS_AUD" => Some("fixture".into()),
                "OLYMPUS_PUBLIC_ORIGIN"
                | "OLYMPUS_OIDC_ISSUER"
                | "OLYMPUS_OIDC_AUTHORIZE_URL"
                | "OLYMPUS_OIDC_TOKEN_URL"
                | "OLYMPUS_OIDC_JWKS_URL"
                | "OLYMPUS_CF_ACCESS_ISSUER"
                | "OLYMPUS_CF_ACCESS_JWKS_URL"
                | "OLYMPUS_GITHUB_OIDC_ISSUER"
                | "OLYMPUS_GITHUB_OIDC_JWKS_URL" => Some("https://identity.example".into()),
                _ => None,
            }
        });
        assert!(
            config.is_err(),
            "production accepted non-HTTPS {insecure_key}"
        );
    }
}

#[tokio::test]
async fn machine_routes_rate_limit_unauthenticated_sources_independently() {
    use axum::extract::ConnectInfo;
    use olympus_api::{app::build_router_with_auth, auth::config::AuthConfig};
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    let db = TestDb::fresh().await;
    let config = AuthConfig::from_lookup(|key| match key {
        "OLYMPUS_ENV" => Some("development".into()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
        _ => None,
    })
    .unwrap();
    let router =
        build_router_with_auth(AppState::new(db.app.clone(), Arc::new(SystemClock)), config);
    for path in [
        "/api/v1/machine/ci-results",
        "/api/v1/agent/attempts/00000000-0000-0000-0000-000000000001/heartbeat",
    ] {
        let request = |last| {
            Request::builder()
                .method("POST")
                .uri(path)
                .header("host", "olympus.example.com")
                .header("authorization", "Bearer invalid")
                .extension(ConnectInfo(SocketAddr::new(
                    IpAddr::V4(Ipv4Addr::new(192, 0, 2, last)),
                    1234,
                )))
                .body(Body::empty())
                .unwrap()
        };
        let mut limited = false;
        for _ in 0..512 {
            let response = router.clone().oneshot(request(1)).await.unwrap();
            if response.status() == StatusCode::TOO_MANY_REQUESTS {
                limited = true;
                break;
            }
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        }
        assert!(
            limited,
            "invalid credentials must be rate limited by source on {path}"
        );
        assert_eq!(
            router.clone().oneshot(request(2)).await.unwrap().status(),
            StatusCode::UNAUTHORIZED,
            "another source must remain independent"
        );
    }
}

fn production_webhook_fixture_config(
    proxy_cidrs: Option<&str>,
) -> Result<olympus_api::auth::config::AuthConfig, olympus_api::auth::config::AuthConfigError> {
    olympus_api::auth::config::AuthConfig::from_lookup(|key| match key {
        "OLYMPUS_ENV" => Some("production".into()),
        "OLYMPUS_WEBHOOK_INGRESS_ATTESTATION" => {
            Some("authenticated-source-and-protected-headers".into())
        }
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
        "OLYMPUS_PUBLIC_ORIGIN" => Some("https://olympus.example.com".into()),
        "OLYMPUS_OIDC_CLIENT_ID" | "OLYMPUS_OIDC_CLIENT_SECRET" | "OLYMPUS_CF_ACCESS_AUD" => {
            Some("fixture".into())
        }
        "OLYMPUS_OIDC_ISSUER"
        | "OLYMPUS_OIDC_AUTHORIZE_URL"
        | "OLYMPUS_OIDC_TOKEN_URL"
        | "OLYMPUS_OIDC_JWKS_URL"
        | "OLYMPUS_CF_ACCESS_ISSUER"
        | "OLYMPUS_CF_ACCESS_JWKS_URL" => Some("https://identity.example/test".into()),
        "OLYMPUS_GITHUB_WEBHOOK_SECRET" => Some("test-webhook-secret".into()),
        "OLYMPUS_TRUSTED_PROXY_CIDRS" => proxy_cidrs.map(str::to_owned),
        _ => None,
    })
}

#[test]
fn production_requires_explicit_nonempty_trusted_ingress() {
    for proxy in [None, Some(""), Some("  ")] {
        assert!(
            production_webhook_fixture_config(proxy).is_err(),
            "missing or empty trusted proxy CIDRs must fail closed"
        );
    }
    assert!(production_webhook_fixture_config(Some("10.0.0.0/8")).is_ok());
}

#[tokio::test]
async fn production_webhook_requires_trusted_tcp_peer_despite_spoofed_headers() {
    use axum::extract::ConnectInfo;
    use olympus_api::app::build_router_with_auth;
    use std::net::SocketAddr;
    let db = TestDb::fresh().await;
    let config = production_webhook_fixture_config(Some("10.0.0.0/8")).expect("production fixture");
    let router =
        build_router_with_auth(AppState::new(db.app.clone(), Arc::new(SystemClock)), config);
    let send = |peer: Option<SocketAddr>, delivery: &str| {
        let mut builder = Request::builder()
            .method("POST")
            .uri("/api/v1/webhooks/github")
            .header("host", "olympus.example.com")
            .header("cf-connecting-ip", "10.1.2.3")
            .header("x-forwarded-for", "10.1.2.3")
            .header("x-github-delivery", delivery)
            .header("x-github-event", "pull_request")
            .header(
                "x-hub-signature-256",
                "sha256=805905938d918257d9a85bbcd78cc5dd600f6c706ebbc24f87e8c913585d6ea7",
            );
        if let Some(peer) = peer {
            builder = builder.extension(ConnectInfo(peer));
        }
        router
            .clone()
            .oneshot(builder.body(Body::from(r#"{"action":"opened"}"#)).unwrap())
    };
    let trusted = send(Some("10.1.2.3:1234".parse().unwrap()), "trusted")
        .await
        .unwrap();
    assert_eq!(
        trusted.status(),
        StatusCode::ACCEPTED,
        "valid trusted webhook"
    );
    for (peer, delivery) in [
        (Some("192.0.2.1:1234".parse().unwrap()), "untrusted"),
        (None, "missing-peer"),
    ] {
        let response = send(peer, delivery).await.unwrap();
        assert!(
            response.status().is_client_error(),
            "untrusted or absent TCP peer must be rejected, got {}",
            response.status()
        );
    }
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM webhook_delivery WHERE delivery_id IN ('untrusted', 'missing-peer')",
    )
    .fetch_one(&db.app)
    .await
    .unwrap();
    assert_eq!(count, 0, "rejected deliveries must not be stored");
}

#[tokio::test]
async fn saturated_source_is_rate_limited_before_reading_machine_body() {
    use axum::extract::ConnectInfo;
    use olympus_api::{app::build_router_with_auth, auth::config::AuthConfig};
    use std::net::SocketAddr;
    let db = TestDb::fresh().await;
    let config = AuthConfig::from_lookup(|key| match key {
        "OLYMPUS_ENV" => Some("development".into()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
        _ => None,
    })
    .unwrap();
    let router =
        build_router_with_auth(AppState::new(db.app.clone(), Arc::new(SystemClock)), config);
    let request = |body: Body| {
        Request::builder()
            .method("POST")
            .uri("/api/v1/machine/ci-results")
            .header("host", "olympus.example.com")
            .header("authorization", "Bearer invalid")
            .extension(ConnectInfo(
                "192.0.2.77:1234".parse::<SocketAddr>().unwrap(),
            ))
            .body(body)
            .unwrap()
    };
    let mut limited = false;
    for _ in 0..512 {
        if router
            .clone()
            .oneshot(request(Body::empty()))
            .await
            .unwrap()
            .status()
            == StatusCode::TOO_MANY_REQUESTS
        {
            limited = true;
            break;
        }
    }
    assert!(limited, "fixture must saturate source limit");
    let response = router
        .oneshot(request(Body::from(vec![0; 65_537])))
        .await
        .unwrap();
    assert_eq!(
        response.status(),
        StatusCode::TOO_MANY_REQUESTS,
        "rate limit must run before body collection"
    );
}

#[test]
fn production_requires_exact_webhook_ingress_attestation() {
    use olympus_api::auth::config::AuthConfig;
    for (attestation, expected) in [
        (None, false),
        (Some(""), false),
        (Some("wrong"), false),
        (Some("authenticated-source-and-protected-headers "), false),
        (Some("authenticated-source-and-protected-headers"), true),
    ] {
        let config = AuthConfig::from_lookup(|key| match key {
            "OLYMPUS_ENV" => Some("production".into()),
            "OLYMPUS_WEBHOOK_INGRESS_ATTESTATION" => attestation.map(str::to_owned),
            "OLYMPUS_TRUSTED_PROXY_CIDRS" => Some("127.0.0.1/32".into()),
            "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
            "OLYMPUS_OIDC_CLIENT_ID" | "OLYMPUS_OIDC_CLIENT_SECRET" | "OLYMPUS_CF_ACCESS_AUD" => {
                Some("fixture".into())
            }
            "OLYMPUS_PUBLIC_ORIGIN"
            | "OLYMPUS_OIDC_ISSUER"
            | "OLYMPUS_OIDC_AUTHORIZE_URL"
            | "OLYMPUS_OIDC_TOKEN_URL"
            | "OLYMPUS_OIDC_JWKS_URL"
            | "OLYMPUS_CF_ACCESS_ISSUER"
            | "OLYMPUS_CF_ACCESS_JWKS_URL" => Some("https://identity.example".into()),
            _ => None,
        });
        assert_eq!(config.is_ok(), expected, "attestation {attestation:?}");
    }
}

#[test]
fn production_process_starts_with_attested_configuration() {
    use std::{
        io::{BufRead, BufReader},
        process::{Command, Stdio},
        sync::mpsc,
        time::Duration,
    };
    let artifact_root = tempfile::TempDir::new().expect("artifact root");
    let repo_cache = tempfile::TempDir::new().expect("repository cache");
    let worktree_root = tempfile::TempDir::new().expect("worktree root");
    let mut command = Command::new(env!("CARGO_BIN_EXE_olympus-api"));
    command
        .env_clear()
        .env(
            "OLYMPUS_DATABASE_URL",
            "postgres://olympus_app@127.0.0.1:1/none",
        )
        .env(
            "OLYMPUS_AGENT_TOKEN_KEY",
            "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
        )
        .env("OLYMPUS_REPO_CACHE", repo_cache.path())
        .env("OLYMPUS_WORKTREE_ROOT", worktree_root.path())
        .env("OLYMPUS_ENV", "production")
        .env("OLYMPUS_ARTIFACT_ROOT", artifact_root.path())
        .env("OLYMPUS_API_BIND", "127.0.0.1:0")
        .env(
            "OLYMPUS_WEBHOOK_INGRESS_ATTESTATION",
            "authenticated-source-and-protected-headers",
        )
        .env("OLYMPUS_TRUSTED_PROXY_CIDRS", "127.0.0.1/32")
        .env("OLYMPUS_ALLOWED_HOSTS", "olympus.example.com")
        .env("OLYMPUS_OIDC_CLIENT_ID", "fixture")
        .env("OLYMPUS_OIDC_CLIENT_SECRET", "fixture")
        .env("OLYMPUS_CF_ACCESS_AUD", "fixture");
    for key in [
        "OLYMPUS_PUBLIC_ORIGIN",
        "OLYMPUS_OIDC_ISSUER",
        "OLYMPUS_OIDC_AUTHORIZE_URL",
        "OLYMPUS_OIDC_TOKEN_URL",
        "OLYMPUS_OIDC_JWKS_URL",
        "OLYMPUS_CF_ACCESS_ISSUER",
        "OLYMPUS_CF_ACCESS_JWKS_URL",
    ] {
        command.env(key, "https://identity.example");
    }
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let _ = BufReader::new(stdout).read_line(&mut line);
        let _ = sender.send(line);
    });
    let line = receiver.recv_timeout(Duration::from_secs(5));
    let _ = child.kill();
    let _ = child.wait();
    let line = line.expect("production process must emit startup line");
    let started: serde_json::Value =
        serde_json::from_str(&line).expect("production process must start");
    assert_eq!(started["event"], "started");
    assert_eq!(started["service"], "olympus-api");
}

#[tokio::test]
async fn exact_machine_body_limits_are_not_rejected_as_oversize() {
    let (_db, router) = session_fixture(false).await;
    for (path, limit) in [
        ("/api/v1/machine/ci-results", 65_536),
        ("/api/v1/webhooks/github", 1_048_576),
        (
            "/api/v1/agent/attempts/00000000-0000-0000-0000-000000000001/heartbeat",
            4_096,
        ),
    ] {
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(path)
                    .header("host", "olympus.example.com")
                    .body(Body::from(vec![b'x'; limit]))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_ne!(
            response.status(),
            StatusCode::PAYLOAD_TOO_LARGE,
            "{path} at its limit"
        );
    }
}

#[tokio::test]
async fn webhook_rate_limit_uses_trusted_proxy_source_and_ignores_spoofing() {
    use axum::extract::ConnectInfo;
    use olympus_api::{app::build_router_with_auth, auth::config::AuthConfig};
    use std::net::SocketAddr;
    let db = TestDb::fresh().await;
    let config = AuthConfig::from_lookup(|key| match key {
        "OLYMPUS_ENV" => Some("development".into()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
        "OLYMPUS_TRUSTED_PROXY_CIDRS" => Some("10.0.0.0/8".into()),
        "OLYMPUS_GITHUB_WEBHOOK_SECRET" => Some("test-webhook-secret".into()),
        _ => None,
    })
    .unwrap();
    let router =
        build_router_with_auth(AppState::new(db.app.clone(), Arc::new(SystemClock)), config);
    let send = |peer: &str, forwarded: &str| {
        let req = Request::builder()
            .method("POST")
            .uri("/api/v1/webhooks/github")
            .header("host", "olympus.example.com")
            .header("cf-connecting-ip", forwarded)
            .header("x-github-delivery", "same-delivery")
            .header("x-github-event", "pull_request")
            .header(
                "x-hub-signature-256",
                "sha256=805905938d918257d9a85bbcd78cc5dd600f6c706ebbc24f87e8c913585d6ea7",
            )
            .extension(ConnectInfo(peer.parse::<SocketAddr>().unwrap()))
            .body(Body::from(r#"{"action":"opened"}"#))
            .unwrap();
        router.clone().oneshot(req)
    };
    for i in 0..30 {
        let response = send("10.0.0.1:1234", "192.0.2.1").await.unwrap();
        assert_ne!(
            response.status(),
            StatusCode::TOO_MANY_REQUESTS,
            "request {i}"
        );
    }
    let limited = send("10.0.0.1:1234", "192.0.2.1").await.unwrap();
    assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(limited.headers().get("retry-after").is_some());
    assert_ne!(
        send("10.0.0.1:1234", "192.0.2.2").await.unwrap().status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    for i in 0..30 {
        assert_ne!(
            send("198.51.100.1:1234", &format!("203.0.113.{}", i + 1))
                .await
                .unwrap()
                .status(),
            StatusCode::TOO_MANY_REQUESTS
        );
    }
    assert_eq!(
        send("198.51.100.1:1234", "203.0.113.99")
            .await
            .unwrap()
            .status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_ne!(
        send("198.51.100.2:1234", "203.0.113.99")
            .await
            .unwrap()
            .status(),
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
async fn heartbeat_rate_limit_is_per_attempt() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use olympus_api::{
        app::build_router_with_auth,
        auth::{config::AuthConfig, machine::agent_token::mint_agent_token},
    };
    use olympus_domain::ids::AttemptId;
    use olympus_testkit::new_id;
    let db = TestDb::fresh().await;
    let key = [42_u8; 32];
    let config = AuthConfig::from_lookup(|name| match name {
        "OLYMPUS_ENV" => Some("development".into()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
        "OLYMPUS_AGENT_TOKEN_KEY" => Some(STANDARD.encode(key)),
        _ => None,
    })
    .unwrap();
    let router =
        build_router_with_auth(AppState::new(db.app.clone(), Arc::new(SystemClock)), config);
    let attempt = AttemptId(new_id());
    let other = AttemptId(new_id());
    let send = |id| {
        let token = mint_agent_token(
            &key,
            id,
            1,
            chrono::Utc::now() + chrono::Duration::minutes(5),
        );
        router.clone().oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/agent/attempts/{id}/heartbeat"))
                .header("host", "olympus.example.com")
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
    };
    for i in 0..20 {
        assert_eq!(
            send(attempt).await.unwrap().status(),
            StatusCode::CONFLICT,
            "{i}"
        );
    }
    let limited = send(attempt).await.unwrap();
    assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(limited.headers().get("retry-after").is_some());
    assert_eq!(send(other).await.unwrap().status(), StatusCode::CONFLICT);
}

#[tokio::test]
async fn agent_heartbeat_succeeds_then_reclaimed_fence_is_stale() {
    use olympus_domain::{domain::actor::Actor, ids::MemberId};
    use olympus_postgres::workflow::seed::create_project_with_default_workflow;
    use olympus_testkit::{fixtures::insert_task, new_id};
    let (db, router) = session_fixture(false).await;
    let project = create_project_with_default_workflow(
        &db.app,
        &SystemClock,
        "freshness",
        "Freshness",
        &Actor::Owner(MemberId(new_id())),
    )
    .await
    .expect("test fixture must be valid");
    let task = insert_task(&db, project, "FRESH-1", "Task").await;
    let body = serde_json::json!({"task_id":task.id.to_string(),"expected_task_revision":1,"source_revision":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","role_policy":{"schema_version":1,"roles":{}},"budget":{"schema_version":1,"max_wall_clock_ms":7200000,"max_attempts_per_step":3,"max_cost_usd_micros":null},"route":{"schema_version":1,"kind":"production_only","targets":["production"]}});
    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/projects/{project}/runs"))
                .header("host", "olympus.example.com")
                .header("origin", "https://olympus.example.com")
                .header("x-csrf-token", "csrf-fixture")
                .header("cookie", "olympus_session=test-session-token")
                .header("idempotency-key", "fresh-test")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .expect("test fixture must be valid"),
        )
        .await
        .expect("test fixture must be valid");
    assert_eq!(response.status(), StatusCode::CREATED);
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("test fixture must be valid");
    let result: serde_json::Value =
        serde_json::from_slice(&bytes).expect("test fixture must be valid");
    let _run = result["run"]["id"]
        .as_str()
        .expect("test fixture must be valid");
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use olympus_api::{
        app::build_router_with_auth,
        auth::{config::AuthConfig, machine::agent_token::mint_agent_token},
    };
    use olympus_postgres::{
        storage::claims::ClaimConfig, storage::claims::claim_next, storage::claims::reclaim_expired,
    };
    let claim_config = ClaimConfig::default();
    let claim = claim_next(&db.app, &SystemClock, "test-worker", &claim_config)
        .await
        .unwrap()
        .expect("ready step");
    let key = [42_u8; 32];
    let config = AuthConfig::from_lookup(|name| match name {
        "OLYMPUS_ENV" => Some("development".into()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
        "OLYMPUS_AGENT_TOKEN_KEY" => Some(STANDARD.encode(key)),
        _ => None,
    })
    .unwrap();
    let machine =
        build_router_with_auth(AppState::new(db.app.clone(), Arc::new(SystemClock)), config);
    let token = mint_agent_token(
        &key,
        claim.attempt_id,
        claim.fencing_token,
        chrono::Utc::now() + chrono::Duration::minutes(5),
    );
    let send = || {
        machine.clone().oneshot(
            Request::builder()
                .method("POST")
                .uri(format!(
                    "/api/v1/agent/attempts/{}/heartbeat",
                    claim.attempt_id
                ))
                .header("host", "olympus.example.com")
                .header("authorization", format!("Bearer {token}"))
                .body(Body::from({
                    let mut body = b"{}".to_vec();
                    body.resize(4_096, b' ');
                    body
                }))
                .unwrap(),
        )
    };
    let response = send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: serde_json::Value = serde_json::from_slice(
        &axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    assert!(body["lease_expires_at"].is_string());
    assert_eq!(body["cancel_requested"], false);
    sqlx::query("UPDATE olympus.step SET lease_expires_at=now()-interval '1 second' WHERE id=$1")
        .bind(claim.step_id.as_uuid())
        .execute(&db.admin)
        .await
        .unwrap();
    assert!(
        !reclaim_expired(&db.app, &SystemClock, "reclaimer", &claim_config)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        claim_next(&db.app, &SystemClock, "new-worker", &claim_config)
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(send().await.unwrap().status(), StatusCode::CONFLICT);
}
