//! The decision, view and revoke routes of a signed-in member.

use axum::http::StatusCode;
use chrono::Duration;
use serde_json::{Value, json};

use super::support::{
    CSRF, OBSERVER, ORIGIN, OWNER, Stage, World, assert_refused, claim_body, with, world, world_at,
};

/// The positive control of the refusal tests: the owner can still approve, and one record appears.
async fn owner_still_approves(world: &World) {
    world.approve().await;
    assert_eq!(world.count("release_approval").await, 1);
}

#[tokio::test]
async fn owner_approves_current_candidate_with_four_key_subject() {
    let world = world().await;
    let view = world.view(OWNER).await;
    assert_eq!(view["state"], "ready_for_approval", "{view}");
    assert_eq!(view["approval_id"], Value::Null);
    assert_eq!(view["operation"], Value::Null);

    let (id, subject) = world.approve().await;
    let stored: Value = sqlx::query_scalar("SELECT subject FROM olympus.approval WHERE id = $1")
        .bind(id)
        .fetch_one(&world.db.admin)
        .await
        .expect("approval subject");
    assert_eq!(stored, subject);

    let view = world.view(OWNER).await;
    assert_eq!(view["state"], "approved", "{view}");
    assert_eq!(view["subject"], subject);
    assert_eq!(view["approval_id"], json!(id));
    assert_eq!(
        view["operation"],
        json!({"key":world.operation_key(),"state":"reserved"})
    );
    let at = |key: &str| -> chrono::DateTime<chrono::Utc> {
        serde_json::from_value(view[key].clone()).expect("timestamp")
    };
    assert_eq!(at("expires_at") - at("decided_at"), Duration::seconds(1800));

    world.clock.advance(Duration::seconds(1801));
    assert_eq!(world.view(OWNER).await["state"], "expired");
}

#[tokio::test]
async fn subject_with_extra_key_is_422() {
    let world = world().await;
    let subject = with(&world.subject().await, "namespace", "apps-production");
    assert_refused(
        world.decide(OWNER, &subject).await,
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid_subject",
    );
    world.assert_nothing_approved().await;
}

#[tokio::test]
async fn subject_with_missing_key_is_422() {
    let world = world().await;
    let mut subject = world.subject().await;
    subject
        .as_object_mut()
        .expect("object")
        .remove("source_sha");
    assert_refused(
        world.decide(OWNER, &subject).await,
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid_subject",
    );
    world.assert_nothing_approved().await;
}

/// A subject of the right shape for a run that has no complete candidate.
fn made_up_subject() -> Value {
    json!({"target":"constant-learning-production","image_digest":super::support::digest(),
        "source_sha":"a".repeat(40),"verification_revision":"0".repeat(64)})
}

#[tokio::test]
async fn approval_without_candidate_is_409() {
    let world = world_at(Stage::Waiting).await;
    assert_refused(
        world.decide(OWNER, &made_up_subject()).await,
        StatusCode::CONFLICT,
        "candidate_not_found",
    );
    world.assert_nothing_approved().await;
    let view = world.view(OWNER).await;
    assert_eq!(view["state"], "blocked", "{view}");
    assert_eq!(view["subject"], Value::Null);
}

#[tokio::test]
async fn unqualified_candidate_is_409_with_reasons() {
    let world = world_at(Stage::Waiting).await;
    olympus_testkit::release::record_producer_evidence(
        &world.db.app,
        world.clock.clone(),
        world.project,
        world.run,
        olympus_domain::release::EvidenceKind::Build,
        &super::support::digest(),
        1,
    )
    .await;
    let (status, value) = world.decide(OWNER, &made_up_subject()).await;
    assert_eq!(value["error"]["code"], "candidate_not_qualified", "{value}");
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        value["error"]["reasons"],
        json!(["missing_tests", "missing_smoke", "missing_pair"])
    );
    world.assert_nothing_approved().await;
}

#[tokio::test]
async fn approval_before_step_waits_is_409() {
    let world = world_at(Stage::Started).await;
    assert_refused(
        world.decide(OWNER, &world.subject().await).await,
        StatusCode::CONFLICT,
        "approval_not_waiting",
    );
    world.assert_nothing_approved().await;
}

#[tokio::test]
async fn replayed_decision_is_duplicate() {
    let world = world().await;
    let (_, subject) = world.approve().await;
    let (status, value) = world.decide(OWNER, &subject).await;
    assert_eq!(
        (status, value),
        (StatusCode::OK, json!({"status":"duplicate"}))
    );
    for table in ["approval", "release_approval"] {
        assert_eq!(world.count(table).await, 1, "{table}");
    }
}

#[tokio::test]
async fn observer_cannot_approve() {
    let world = world().await;
    world
        .member("observer", OBSERVER, Some(world.project))
        .await;
    assert_refused(
        world.decide(OBSERVER, &world.subject().await).await,
        StatusCode::FORBIDDEN,
        "forbidden",
    );
    world.assert_nothing_approved().await;
    owner_still_approves(&world).await;
}

#[tokio::test]
async fn observer_reads_view() {
    let world = world().await;
    world
        .member("observer", OBSERVER, Some(world.project))
        .await;
    let view = world.view(OBSERVER).await;
    let mut keys: Vec<&str> = view
        .as_object()
        .expect("view")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "approval_id",
            "decided_at",
            "decided_by",
            "expires_at",
            "node_key",
            "operation",
            "state",
            "subject",
            "verdict"
        ]
    );
    assert_eq!(view["node_key"], "approval");
    assert_eq!(view["state"], "ready_for_approval");
    assert_eq!(view["subject"], world.subject().await);
    assert_eq!(view["verdict"], json!({"qualified":true,"reasons":[]}));
    assert_refused(
        world
            .get(&world.view_uri(world.project, "ci"), OBSERVER)
            .await,
        StatusCode::NOT_FOUND,
        "approval_not_found",
    );
}

#[tokio::test]
async fn revoke_requires_owner() {
    let world = world().await;
    world
        .member("observer", OBSERVER, Some(world.project))
        .await;
    assert_refused(
        world.revoke(OWNER, "too early").await,
        StatusCode::NOT_FOUND,
        "approval_not_found",
    );
    world.approve().await;
    assert_refused(
        world.revoke(OBSERVER, "no").await,
        StatusCode::FORBIDDEN,
        "forbidden",
    );
    for reason in [String::new(), "x".repeat(501)] {
        assert_refused(
            world.revoke(OWNER, &reason).await,
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_request",
        );
    }
    let uri = format!("{}/revoke", world.view_uri(world.project, "approval"));
    assert_refused(
        world
            .post_human(&uri, OWNER, ORIGIN, None, &json!({"reason":"no csrf"}))
            .await,
        StatusCode::FORBIDDEN,
        "csrf_failed",
    );
    assert_eq!(world.count("release_approval_event").await, 0);
    for expected in ["revoked", "duplicate"] {
        let (status, value) = world.revoke(OWNER, &"x".repeat(500)).await;
        assert_eq!(
            (status, value),
            (StatusCode::OK, json!({"status":expected}))
        );
    }
    assert_eq!(world.history("release.approval.revoked").await, 1);
}

async fn assert_changed_subject_refused(key: &str, value: String) {
    let world = world().await;
    let subject = with(&world.subject().await, key, value);
    assert_refused(
        world.decide(OWNER, &subject).await,
        StatusCode::CONFLICT,
        "approval_subject_mismatch",
    );
    world.assert_nothing_approved().await;
}

#[tokio::test]
async fn changed_digest_is_rejected() {
    assert_changed_subject_refused(
        "image_digest",
        olympus_testkit::release::release_digest('9'),
    )
    .await;
}

#[tokio::test]
async fn changed_source_sha_is_rejected() {
    assert_changed_subject_refused("source_sha", "b".repeat(40)).await;
}

#[tokio::test]
async fn changed_verification_revision_is_rejected() {
    let world = world().await;
    let stale = world.subject().await;
    world.new_evidence().await;
    assert_ne!(world.subject().await, stale);
    assert_refused(
        world.decide(OWNER, &stale).await,
        StatusCode::CONFLICT,
        "approval_subject_mismatch",
    );
    world.assert_nothing_approved().await;
    owner_still_approves(&world).await;
}

#[tokio::test]
async fn relabelled_production_binding_is_rejected() {
    let world = world().await;
    let subject = with(
        &world.subject().await,
        "target",
        "constant-learning-staging",
    );
    assert_refused(
        world.decide(OWNER, &subject).await,
        StatusCode::CONFLICT,
        "approval_subject_mismatch",
    );
    world.assert_nothing_approved().await;
    let (id, approved) = world.approve().await;
    let relabelled = with(&approved, "target", "constant-learning-staging");
    assert_refused(
        world.claim(&claim_body(id, &relabelled, "100", 1)).await,
        StatusCode::CONFLICT,
        "target_mismatch",
    );
}

#[tokio::test]
async fn superseded_candidate_is_denied_for_approval_and_claim() {
    let before = world().await;
    let subject = before.subject().await;
    before.supersede().await;
    assert_refused(
        before.decide(OWNER, &subject).await,
        StatusCode::CONFLICT,
        "candidate_superseded",
    );
    before.assert_nothing_approved().await;
    assert_eq!(before.view(OWNER).await["state"], "superseded");

    let after = world().await;
    let (id, subject) = after.approve().await;
    after.supersede().await;
    assert_refused(
        after.claim(&claim_body(id, &subject, "100", 1)).await,
        StatusCode::CONFLICT,
        "candidate_superseded",
    );
    assert_eq!(after.view(OWNER).await["state"], "superseded");
}

#[tokio::test]
async fn stale_session_cannot_approve() {
    let world = world().await;
    let subject = world.subject().await;
    world.clock.advance(Duration::seconds(601));
    let (status, value) = world.decide(OWNER, &subject).await;
    assert_refused((status, value), StatusCode::UNAUTHORIZED, "reauth_required");
    world.assert_nothing_approved().await;
    world.clock.advance(Duration::seconds(-1));
    owner_still_approves(&world).await;
}

#[tokio::test]
async fn cross_site_post_cannot_approve() {
    let world = world().await;
    let body = json!({"decision":"approved","subject":world.subject().await,"comment":""});
    let uri = world.decision_uri(world.project);
    for (origin, csrf) in [
        ("https://evil.example", Some(CSRF)),
        (ORIGIN, None),
        (ORIGIN, Some("wrong-token")),
    ] {
        assert_refused(
            world.post_human(&uri, OWNER, origin, csrf, &body).await,
            StatusCode::FORBIDDEN,
            "csrf_failed",
        );
    }
    world.assert_nothing_approved().await;
    owner_still_approves(&world).await;
}

#[tokio::test]
async fn get_decision_is_405() {
    let world = world().await;
    let (status, value) = world.get(&world.decision_uri(world.project), OWNER).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{value}");
    world.assert_nothing_approved().await;
    owner_still_approves(&world).await;
}

#[tokio::test]
async fn machine_principal_cannot_post_decision() {
    let world = world().await;
    let body = json!({"decision":"approved","subject":world.subject().await,"comment":""})
        .to_string()
        .into_bytes();
    let uri = world.decision_uri(world.project);
    for (token, status) in [
        (world.channel_token(), StatusCode::FORBIDDEN),
        (world.deploy_token(), StatusCode::UNAUTHORIZED),
        ("not-a-token".to_owned(), StatusCode::UNAUTHORIZED),
    ] {
        let (answer, _, value) = world.post_bearer(&uri, &token, body.clone()).await;
        assert_eq!(answer, status, "{value}");
    }
    world.assert_nothing_approved().await;
    owner_still_approves(&world).await;
}

#[tokio::test]
async fn cross_project_decision_is_404() {
    let world = world().await;
    let body = json!({"decision":"approved","subject":world.subject().await,"comment":""});
    let (status, value) = world
        .post_human(
            &world.decision_uri(world.other),
            OWNER,
            ORIGIN,
            Some(CSRF),
            &body,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{value}");
    world.assert_nothing_approved().await;
    owner_still_approves(&world).await;
}

#[tokio::test]
async fn cross_project_view_is_404() {
    let world = world().await;
    world.member("observer", OBSERVER, Some(world.other)).await;
    assert_refused(
        world
            .get(&world.view_uri(world.other, "approval"), OWNER)
            .await,
        StatusCode::NOT_FOUND,
        "run_not_found",
    );
    let (status, value) = world
        .get(&world.view_uri(world.project, "approval"), OBSERVER)
        .await;
    assert!(
        matches!(status, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND),
        "{status} {value}"
    );
    assert_eq!(value.get("approval"), None);
    assert_eq!(world.view(OWNER).await["state"], "ready_for_approval");
}

#[tokio::test]
async fn moved_target_is_candidate_stale_target() {
    let world = world().await;
    let subject = world.subject().await;
    sqlx::query("UPDATE olympus.release_target SET base_digest = $2 WHERE project_id = $1")
        .bind(world.project.as_uuid())
        .bind(olympus_testkit::release::release_digest('5'))
        .execute(&world.db.admin)
        .await
        .expect("move the target");
    assert_refused(
        world.decide(OWNER, &subject).await,
        StatusCode::CONFLICT,
        "candidate_stale_target",
    );
    world.assert_nothing_approved().await;
}

#[tokio::test]
async fn graph_without_deploy_step_is_refused() {
    let world = world().await;
    // Published graphs are immutable, so the fixture removes the edge with triggers off.
    let mut tx = world.db.admin.begin().await.expect("begin");
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await
        .expect("disable triggers");
    let changed = sqlx::query("UPDATE olympus.workflow_revision SET graph = jsonb_set(graph, '{edges}', (SELECT jsonb_agg(e) FROM jsonb_array_elements(graph->'edges') e WHERE e->>'to' <> 'deploy')) WHERE project_id = $1")
        .bind(world.project.as_uuid())
        .execute(&mut *tx)
        .await
        .expect("remove the deploy edge");
    assert_eq!(changed.rows_affected(), 1);
    tx.commit().await.expect("commit");
    assert_refused(
        world.decide(OWNER, &world.subject().await).await,
        StatusCode::CONFLICT,
        "deploy_step_missing",
    );
    world.assert_nothing_approved().await;
}
