//! The claim and report routes of the Helios guard.

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use serde_json::{Value, json};
use tokio::task::JoinSet;
use uuid::Uuid;

use super::support::{
    OWNER, Stage, World, assert_refused, claim_body, code, digest, report_body, with, world,
    world_at,
};

#[tokio::test]
async fn stale_live_digest_is_target_revision_stale() {
    let world = world_at(Stage::Waiting).await;
    let live = olympus_testkit::release::release_digest('5');
    sqlx::query("UPDATE olympus.release_target SET base_digest = $2 WHERE project_id = $1")
        .bind(world.project.as_uuid())
        .bind(&live)
        .execute(&world.db.admin)
        .await
        .expect("live digest");
    olympus_testkit::release::seed_qualified_candidate(
        &world.db.app,
        &world.db.admin,
        world.clock.clone(),
        world.project,
        world.run,
        &digest(),
    )
    .await;
    let (id, subject) = world.approve().await;
    let body = claim_body(id, &subject, "100", 1);
    for stale in [Value::Null, json!(digest())] {
        assert_refused(
            world.claim(&with(&body, "live_digest", stale)).await,
            StatusCode::CONFLICT,
            "target_revision_stale",
        );
    }
    let (status, value) = world.claim(&with(&body, "live_digest", live.clone())).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    assert_eq!(value["status"], "claimed");
    assert_eq!(value["target_revision"], live);
}

#[tokio::test]
async fn revoked_approval_cannot_be_claimed() {
    let world = world().await;
    let (id, subject) = world.approve().await;
    let (status, value) = world.revoke(OWNER, "changed my mind").await;
    assert_eq!(status, StatusCode::OK, "{value}");
    assert_eq!(world.view(OWNER).await["state"], "revoked");
    assert_refused(
        world.claim(&claim_body(id, &subject, "100", 1)).await,
        StatusCode::CONFLICT,
        "approval_revoked",
    );
    assert_eq!(world.operation().await.0, "reserved");
    assert_eq!(
        world.claim_rejections().await,
        [json!({"schema_version":1,"reason":"approval_revoked"})]
    );
}

#[tokio::test]
async fn revoke_after_claim_is_409() {
    let world = world().await;
    let (id, subject) = world.approve().await;
    let (status, value) = world.claim(&claim_body(id, &subject, "100", 1)).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    assert_refused(
        world.revoke(OWNER, "too late").await,
        StatusCode::CONFLICT,
        "already_consumed",
    );
    assert_eq!(world.view(OWNER).await["state"], "deploying");
}

#[tokio::test]
async fn cross_project_claim_is_approval_not_found() {
    let world = world().await;
    let (id, subject) = world.approve().await;
    let body = claim_body(id, &subject, "100", 1);
    assert_refused(
        world
            .claim_as(&world.other_deploy_token_for(&body), &body)
            .await,
        StatusCode::NOT_FOUND,
        "approval_not_found",
    );
    assert_eq!(world.operation().await.0, "reserved");
    let (status, value) = world.claim(&body).await;
    assert_eq!(status, StatusCode::OK, "{value}");
}

#[tokio::test]
async fn second_claim_by_other_run_is_consumed() {
    let world = world().await;
    let (id, subject) = world.approve().await;
    let (status, value) = world.claim(&claim_body(id, &subject, "100", 1)).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    assert_eq!(
        value,
        json!({"status":"claimed","operation_key":world.operation_key(),"action":"deploy",
            "target":"constant-learning-production","namespace":"apps-production",
            "deployment":"constant-learning","image":olympus_testkit::release::RELEASE_IMAGE,
            "image_digest":subject["image_digest"],"source_sha":subject["source_sha"],
            "target_revision":null})
    );
    assert_eq!(world.operation().await.0, "dispatched");
    assert_eq!(world.history("release.approval.consumed").await, 1);
    for (run_id, attempt) in [("101", 1), ("100", 2)] {
        assert_refused(
            world
                .claim(&claim_body(id, &subject, run_id, attempt))
                .await,
            StatusCode::CONFLICT,
            "approval_consumed",
        );
    }
    assert_eq!(world.count("release_approval_event").await, 1);
}

#[tokio::test]
async fn same_run_claim_is_already_claimed() {
    let world = world().await;
    let (id, subject) = world.approve().await;
    let body = claim_body(id, &subject, "100", 1);
    let (status, first) = world.claim(&body).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    let (status, second) = world.claim(&body).await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(second, with(&first, "status", "already_claimed"));
    assert_eq!(world.count("release_approval_event").await, 1);
}

#[tokio::test]
async fn concurrent_claims_yield_one_claimed() {
    let world = world().await;
    let (id, subject) = world.approve().await;
    let mut claims = JoinSet::new();
    for index in 0..8 {
        let router = world.router.clone();
        let body = claim_body(id, &subject, &format!("{}", 200 + index), 1);
        let token = world.deploy_token_for(&body);
        let request = Request::builder()
            .method("POST")
            .uri("/api/v1/machine/release/claim")
            .header("host", "olympus.example.com")
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        claims.spawn(async move {
            let response = tower::ServiceExt::oneshot(router, request)
                .await
                .expect("router must respond");
            let status = response.status();
            let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .expect("body");
            let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            (status, value)
        });
    }
    let answers = tokio::time::timeout(std::time::Duration::from_secs(30), claims.join_all())
        .await
        .expect("all claims answer");
    let claimed = answers
        .iter()
        .filter(|(status, value)| *status == StatusCode::OK && value["status"] == "claimed")
        .count();
    let consumed = answers
        .iter()
        .filter(|(status, value)| {
            *status == StatusCode::CONFLICT && code(value) == "approval_consumed"
        })
        .count();
    assert_eq!((claimed, consumed), (1, 7), "{answers:?}");
    assert_eq!(world.count("release_approval_event").await, 1);
}

#[tokio::test]
async fn digest_mismatch_wins_over_consumed() {
    let world = world().await;
    let (id, subject) = world.approve().await;
    let (status, value) = world.claim(&claim_body(id, &subject, "100", 1)).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    let other = claim_body(id, &subject, "101", 1);
    for (key, value, expected) in [
        (
            "image_digest",
            olympus_testkit::release::release_digest('9'),
            "digest_mismatch",
        ),
        ("source_sha", "b".repeat(40), "source_mismatch"),
    ] {
        assert_refused(
            world.claim(&with(&other, key, value)).await,
            StatusCode::CONFLICT,
            expected,
        );
    }
}

#[tokio::test]
async fn unknown_approval_is_404() {
    let world = world().await;
    let body = claim_body(Uuid::now_v7(), &world.subject().await, "100", 1);
    assert_refused(
        world.claim(&body).await,
        StatusCode::NOT_FOUND,
        "approval_not_found",
    );
    assert_eq!(
        world.claim_rejections().await,
        [json!({"schema_version":1,"reason":"approval_not_found"})]
    );
    for invalid in [with(&body, "schema_version", 2), with(&body, "extra", true)] {
        assert_refused(
            world.claim(&invalid).await,
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_request",
        );
    }
}

/// Approves and claims as workflow run 100.
async fn claimed(world: &World) -> Value {
    let (id, subject) = world.approve().await;
    let (status, value) = world.claim(&claim_body(id, &subject, "100", 1)).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    claim_body(id, &subject, "100", 1)
}

#[tokio::test]
async fn report_confirms_and_updates_base_digest() {
    let world = world().await;
    let claim = claimed(&world).await;
    let report = report_body(&world.operation_key(), "100", &digest(), world.now());
    let (status, value) = world.report(&report).await;
    assert_eq!(
        (status, value),
        (StatusCode::OK, json!({"status":"confirmed"}))
    );
    assert_eq!(world.operation().await.0, "confirmed");
    assert_eq!(world.base_digest().await, Some(digest()));
    assert_eq!(world.history("release.deployment.confirmed").await, 1);
    assert_eq!(world.view(OWNER).await["state"], "deployed");
    let (status, value) = world.claim(&claim).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    assert_eq!(value["status"], "already_claimed");
    assert_refused(
        world.claim(&with(&claim, "workflow_run_id", "101")).await,
        StatusCode::CONFLICT,
        "approval_consumed",
    );
}

#[tokio::test]
async fn report_with_other_digest_fails_operation() {
    let world = world().await;
    claimed(&world).await;
    let other = olympus_testkit::release::release_digest('9');
    let report = report_body(&world.operation_key(), "100", &other, world.now());
    let (status, value) = world.report(&report).await;
    assert_eq!(
        (status, value),
        (StatusCode::OK, json!({"status":"failed"}))
    );
    let (state, result) = world.operation().await;
    assert_eq!(state, "failed");
    assert_eq!(
        result.expect("result")["reason"],
        "digest_mismatch_after_rollout"
    );
    assert_eq!(world.base_digest().await, None);
    assert_eq!(world.view(OWNER).await["state"], "deploy_failed");
}

#[tokio::test]
async fn report_of_other_run_is_mismatch() {
    let world = world().await;
    claimed(&world).await;
    let report = report_body(&world.operation_key(), "101", &digest(), world.now());
    for body in [
        report.clone(),
        with(
            &with(&report, "workflow_run_id", "100"),
            "workflow_run_attempt",
            2,
        ),
    ] {
        assert_refused(
            world.report(&body).await,
            StatusCode::CONFLICT,
            "operation_mismatch",
        );
    }
    assert_refused(
        world
            .report(&with(&report, "operation_key", "unknown:deploy:0"))
            .await,
        StatusCode::NOT_FOUND,
        "operation_not_found",
    );
    assert_eq!(world.operation().await.0, "dispatched");
}

#[tokio::test]
async fn repeated_report_is_duplicate() {
    let world = world().await;
    claimed(&world).await;
    let report = report_body(&world.operation_key(), "100", &digest(), world.now());
    for expected in ["confirmed", "duplicate"] {
        let (status, value) = world.report(&report).await;
        assert_eq!(
            (status, value),
            (StatusCode::OK, json!({"status":expected}))
        );
    }
    assert_refused(
        world.report(&with(&report, "observed_generation", 8)).await,
        StatusCode::CONFLICT,
        "operation_mismatch",
    );
    assert_eq!(world.history("release.deployment.confirmed").await, 1);
}

#[tokio::test]
async fn evidence_producer_token_cannot_claim() {
    let world = world().await;
    let (id, subject) = world.approve().await;
    let body = claim_body(id, &subject, "100", 1);
    assert_refused(
        world
            .claim_as(&world.producer_token_for(&body), &body)
            .await,
        StatusCode::FORBIDDEN,
        "forbidden",
    );
    assert_eq!(world.operation().await.0, "reserved");
}

#[tokio::test]
async fn claim_rejects_session_cookie() {
    let world = world().await;
    let request = Request::builder()
        .method("POST")
        .uri("/api/v1/machine/release/claim")
        .header("host", "olympus.example.com")
        .header("cookie", format!("olympus_session={OWNER}"))
        .header("content-type", "application/json")
        .body(Body::from("{}"))
        .expect("request");
    let (status, _, value) = world.send(request).await;
    assert_refused(
        (status, value),
        StatusCode::FORBIDDEN,
        "machine_credential_required",
    );
}

#[tokio::test]
async fn claim_body_limit_is_413() {
    let world = world().await;
    let (id, subject) = world.approve().await;
    let claim = claim_body(id, &subject, "100", 1);
    let token = world.deploy_token_for(&claim);
    let mut body = claim.to_string().into_bytes();
    body.resize(4_097, b' ');
    let uri = "/api/v1/machine/release/claim";
    let (status, _, value) = world.post_bearer(uri, &token, body.clone()).await;
    assert_refused(
        (status, value),
        StatusCode::PAYLOAD_TOO_LARGE,
        "payload_too_large",
    );
    body.truncate(4_096);
    let (status, _, value) = world.post_bearer(uri, &token, body).await;
    assert_eq!(status, StatusCode::OK, "{value}");
}

#[tokio::test]
async fn claim_rate_limit_is_429() {
    let world = world().await;
    let token = world.deploy_token();
    let uri = "/api/v1/machine/release/claim";
    for _ in 0..10 {
        let (status, _, value) = world.post_bearer(uri, &token, b"{}".to_vec()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{value}");
    }
    let (status, headers, value) = world.post_bearer(uri, &token, b"{}".to_vec()).await;
    assert_refused(
        (status, value),
        StatusCode::TOO_MANY_REQUESTS,
        "rate_limited",
    );
    assert!(headers.get("retry-after").is_some());
}

#[tokio::test]
async fn claim_for_another_run_than_the_token_is_forbidden() {
    let world = world().await;
    let (id, subject) = world.approve().await;
    let body = claim_body(id, &subject, "100", 1);
    for other in [
        claim_body(id, &subject, "101", 1),
        claim_body(id, &subject, "100", 2),
    ] {
        assert_refused(
            world.claim_as(&world.deploy_token_for(&other), &body).await,
            StatusCode::FORBIDDEN,
            "forbidden",
        );
    }
    assert_eq!(world.operation().await.0, "reserved");
    assert_eq!(world.count("release_approval_event").await, 0);
}

#[tokio::test]
async fn report_for_another_run_than_the_token_is_forbidden() {
    let world = world().await;
    let claim = claimed(&world).await;
    let report = report_body(&world.operation_key(), "100", &digest(), world.now());
    for other in [
        with(&claim, "workflow_run_id", "101"),
        with(&claim, "workflow_run_attempt", 2),
    ] {
        assert_refused(
            world
                .report_as(&world.deploy_token_for(&other), &report)
                .await,
            StatusCode::FORBIDDEN,
            "forbidden",
        );
    }
    assert_eq!(world.operation().await.0, "dispatched");
    assert_eq!(world.base_digest().await, None);
}
