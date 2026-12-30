//! `GET /api/v1/integrations`: names and states only.

use std::sync::Arc;

use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use olympus_api::{
    app::{AppState, build_router_with_auth},
    auth::config::AuthConfig,
    routes::integrations::Integrations,
};
use olympus_platform::clock::SystemClock;
use olympus_testkit::{TestDb, new_id};
use serde_json::{Value, json};
use tower::ServiceExt;

const OBSERVER: &str = "observer-session-token";

/// Every value carries this marker, so that a leak is visible.
const MARK: &str = "do-not-show";

async fn get(
    db: &TestDb,
    settings: &[(&str, &str)],
    session: Option<&str>,
) -> (StatusCode, String) {
    let config = AuthConfig::from_lookup(|key| match key {
        "OLYMPUS_ENV" => Some("development".into()),
        "OLYMPUS_PUBLIC_ORIGIN" => Some("https://olympus.example.com".into()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
        _ => None,
    })
    .expect("configuration");
    let integrations = Integrations::from_lookup(&|key| {
        settings
            .iter()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| (*value).to_owned())
    });
    let state =
        AppState::new(db.app.clone(), Arc::new(SystemClock)).with_integrations(integrations);
    let mut request = Request::builder()
        .uri("/api/v1/integrations")
        .header("host", "olympus.example.com");
    if let Some(session) = session {
        request = request.header("cookie", format!("olympus_session={session}"));
    }
    let response = build_router_with_auth(state, config)
        .oneshot(request.body(Body::empty()).expect("request"))
        .await
        .expect("router must respond");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    (status, String::from_utf8(bytes.to_vec()).expect("text"))
}

async fn database() -> TestDb {
    let db = TestDb::fresh().await;
    let member = new_id();
    sqlx::query("INSERT INTO olympus.member (id, issuer, subject, display_name, role) VALUES ($1, 'https://issuer.example', $2, 'Fixture', 'observer')")
        .bind(member).bind(member.to_string()).execute(&db.app).await.expect("member");
    sqlx::query("INSERT INTO olympus.session (id, token_hash, member_id, csrf_token, auth_time, expires_at) VALUES ($1, sha256($2::bytea), $3, 'csrf', now(), now() + interval '1 hour')")
        .bind(new_id()).bind(OBSERVER.as_bytes()).bind(member).execute(&db.app).await.expect("session");
    db
}

fn states(states: [&str; 6]) -> Value {
    let names = [
        "github",
        "kubernetes",
        "infisical",
        "telemetry",
        "telegram",
        "agents",
    ];
    let list: Vec<Value> = names
        .iter()
        .zip(states)
        .map(|(name, state)| json!({"name": name, "state": state}))
        .collect();
    json!({ "integrations": list })
}

#[tokio::test]
async fn unset_settings_are_reported_as_not_configured() {
    let db = database().await;
    let (status, body) = get(&db, &[("OLYMPUS_GITHUB_PINS", "[]")], Some(OBSERVER)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let body: Value = serde_json::from_str(&body).expect("JSON");
    assert_eq!(
        body,
        states([
            "not_configured",
            "disabled",
            "disabled",
            "not_configured",
            "not_configured",
            "not_configured",
        ])
    );
}

#[tokio::test]
async fn set_settings_are_reported_without_their_values() {
    let db = database().await;
    let settings = [
        ("OLYMPUS_GITHUB_WEBHOOK_SECRET", MARK),
        ("OTEL_EXPORTER_OTLP_ENDPOINT", MARK),
        ("OLYMPUS_OWNER_CHANNEL_KEY", MARK),
        ("OLYMPUS_TELEGRAM_BOT_USERNAME", MARK),
        ("OLYMPUS_AGENT_TOKEN_KEY", MARK),
        ("OLYMPUS_AGENT_API_BIND", MARK),
    ];
    let (status, body) = get(&db, &settings, Some(OBSERVER)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(!body.contains(MARK), "{body}");
    let parsed: Value = serde_json::from_str(&body).expect("JSON");
    assert_eq!(
        parsed,
        states([
            "configured",
            "disabled",
            "disabled",
            "configured",
            "configured",
            "configured",
        ])
    );
}

#[tokio::test]
async fn switched_off_telemetry_and_half_set_pairs_are_told_apart() {
    let db = database().await;
    let settings = [
        ("OLYMPUS_GITHUB_PINS", "[{}]"),
        ("OTEL_EXPORTER_OTLP_ENDPOINT", MARK),
        ("OTEL_SDK_DISABLED", "true"),
        ("OLYMPUS_OWNER_CHANNEL_KEY", MARK),
        ("OLYMPUS_AGENT_TOKEN_KEY", "  "),
        ("OLYMPUS_AGENT_API_BIND", MARK),
    ];
    let (_, body) = get(&db, &settings, Some(OBSERVER)).await;
    let body: Value = serde_json::from_str(&body).expect("JSON");
    assert_eq!(
        body,
        states([
            "configured",
            "disabled",
            "disabled",
            "disabled",
            "not_configured",
            "not_configured",
        ])
    );
}

#[tokio::test]
async fn a_caller_without_a_session_learns_nothing() {
    let db = database().await;
    for session in [None, Some("unknown")] {
        let (status, body) = get(&db, &[], session).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
        assert!(!body.contains("github"), "{body}");
    }
}
