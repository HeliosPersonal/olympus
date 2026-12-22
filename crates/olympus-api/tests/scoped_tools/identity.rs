//! No identity of a browser or an agent reaches an operation, and the webhook secret rotates.

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::TimeDelta;
use olympus_domain::agent_token::mint_agent_token;
use olympus_testkit::github::sign;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tower::ServiceExt;

use crate::support::{World, deliver};

type State<'a> = (&'a str, Vec<(&'a str, &'a str)>, [StatusCode; 2]);

const COOKIE: &str = "olympus_session=test-session-token";

async fn send(router: &axum::Router, request: Request<Body>) -> (StatusCode, Value) {
    let response = router.clone().oneshot(request).await.expect("a response");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("read the body");
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn request(method: &str, uri: &str, headers: &[(&str, &str)]) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "olympus.example.com")
        .header("content-type", "application/json");
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    builder.body(Body::from("{}")).expect("a request")
}

async fn owner_session(world: &World) {
    sqlx::query("INSERT INTO olympus.member (id, issuer, subject, display_name, role) VALUES ('00000000-0000-0000-0000-000000000001', 'https://issuer.example', 'subject', 'Owner', 'owner')")
        .execute(&world.db.admin)
        .await
        .expect("member fixture");
    sqlx::query("INSERT INTO olympus.session (id, token_hash, member_id, csrf_token, auth_time, expires_at) VALUES ('00000000-0000-0000-0000-000000000002', $1, '00000000-0000-0000-0000-000000000001', 'csrf-fixture', now(), now() + interval '1 hour')")
        .bind(Sha256::digest(b"test-session-token").to_vec())
        .execute(&world.db.admin)
        .await
        .expect("session fixture");
}

#[tokio::test]
async fn no_identity_reaches_an_operation() {
    let world = World::new().await;
    owner_session(&world).await;
    let token_key = STANDARD.encode([42; 32]);
    let router = world.router(&[
        ("OLYMPUS_AGENT_TOKEN_KEY", &token_key),
        ("OLYMPUS_GITHUB_WEBHOOK_SECRET", "fake-webhook-secret"),
    ]);
    let claim = &world.developer;
    let bearer = format!(
        "Bearer {}",
        mint_agent_token(
            &[42; 32],
            claim.attempt_id,
            claim.fencing_token,
            world.now() + TimeDelta::hours(1),
        )
    );
    let browser = [
        ("cookie", COOKIE),
        ("origin", "https://olympus.example.com"),
        ("x-csrf-token", "csrf-fixture"),
    ];
    let spoofed = [
        ("x-olympus-actor", "orchestrator:t5"),
        ("x-forwarded-user", "owner@example.com"),
        ("cf-access-authenticated-user-email", "owner@example.com"),
    ];
    let agent = [("authorization", bearer.as_str())];

    // Both credentials are good where they belong.
    let session = request("GET", "/api/v1/auth/session", &browser);
    assert_eq!(send(&router, session).await.0, StatusCode::OK);
    let heartbeat = format!("/api/v1/agent/attempts/{}/heartbeat", claim.attempt_id);
    let beat = request("POST", &heartbeat, &agent);
    assert_eq!(send(&router, beat).await.0, StatusCode::OK);

    for kind in ["git_push", "pr_open", "pr_update", "ci_start"] {
        let uri = format!("/api/v1/agent/attempts/{}/tools/{kind}", claim.attempt_id);
        for headers in [&browser[..], &spoofed[..], &agent[..]] {
            let (status, _) = send(&router, request("POST", &uri, headers)).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{kind} {headers:?}");
        }
    }
    let webhook = request("POST", "/api/v1/webhooks/github", &browser);
    let (status, body) = send(&router, webhook).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "machine_credential_required");
    assert_eq!(
        world.count("SELECT count(*) FROM olympus.tool_call").await,
        0
    );
    assert!(world.github.calls().is_empty());
    assert!(world.github.token_requests().is_empty());
}

#[tokio::test]
async fn webhook_secret_rotation_drill() {
    const SECRET: &str = "OLYMPUS_GITHUB_WEBHOOK_SECRET";
    const PREVIOUS: &str = "OLYMPUS_GITHUB_WEBHOOK_SECRET_PREVIOUS";
    let world = World::new().await;
    let old = "fake-webhook-secret-old";
    let new = "fake-webhook-secret-new";
    let accepted = StatusCode::ACCEPTED;
    let refused = StatusCode::UNAUTHORIZED;
    // The settings of each state and the answer to a delivery signed with the old and new value.
    let states: [State<'_>; 5] = [
        ("old only", vec![(SECRET, old)], [accepted, refused]),
        (
            "new with old as previous",
            vec![(SECRET, new), (PREVIOUS, old)],
            [accepted, accepted],
        ),
        ("new only", vec![(SECRET, new)], [refused, accepted]),
        (
            "a blank previous value is absent",
            vec![(SECRET, new), (PREVIOUS, "  ")],
            [refused, accepted],
        ),
        (
            "a previous value alone",
            vec![(PREVIOUS, old)],
            [refused, refused],
        ),
    ];
    let body = json!({"zen": "x"}).to_string().into_bytes();
    for (index, (name, settings, expected)) in states.into_iter().enumerate() {
        let router = world.router(&settings);
        for (secret, expected) in [old, new].into_iter().zip(expected) {
            let delivery = format!("{index}-{secret}");
            let (status, _) = deliver(
                &router,
                "ping",
                &delivery,
                &sign(secret, &body),
                body.clone(),
            )
            .await;
            assert_eq!(status, expected, "{name}, signed with {secret}");
        }
    }
    assert_eq!(
        world
            .count("SELECT count(*) FROM olympus.webhook_delivery")
            .await,
        5
    );
}
