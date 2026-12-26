//! L12 to L14: a rollback is proposed and waits for its own approval; no staging, no live write.

use std::sync::Arc;

use olympus_app::{
    execution::{StepEngine, WorkQueue},
    release::approval::{
        ClaimRequest, GuardError, ReleaseApproval, RollbackStatement, StatementOutcome,
    },
};
use olympus_domain::{
    domain::actor::Actor,
    ids::{MemberId, RunId},
    release::approval::{ApprovalDenial, ClaimDenial},
};
use olympus_postgres::{
    PgExecution, release::PgReleaseApproval, storage::claims::ClaimConfig,
    workflow::signals::SignalError,
};
use olympus_testkit::{
    ManualClock,
    release::{approve_release, claim_request},
};
use uuid::Uuid;

use crate::{
    gate::Approved,
    harness::REPOSITORY,
    rollout::{Released, deploy_caller, observe},
    world::{Slice, TARGET, count, d0, d1, within},
};

/// L12 to L14.
pub async fn propose(
    slice: &Slice,
    clock: &Arc<ManualClock>,
    run: RunId,
    approved: &Approved,
    released: &Released,
) {
    let admin = &slice.db.admin;
    let approvals = PgReleaseApproval::new(slice.db.app.clone(), clock.clone());
    let statement = RollbackStatement {
        from_digest: d1(),
        to_digest: d0(),
        to_source_sha: "b".repeat(40),
        migrations_added: 0,
        infisical_compatible: true,
        evidence: "restore drill".to_owned(),
    };
    let owner = Actor::Owner(MemberId(Uuid::now_v7()));
    let recorded = approvals
        .record_statement(&owner, slice.project, TARGET, statement)
        .await
        .expect("L12: record the statement");
    assert!(
        matches!(recorded, StatementOutcome::Recorded { .. }),
        "L12: {recorded:?}"
    );
    observe(slice, clock, released.rolled_out).await;
    observe(slice, clock, released.rolled_out).await;
    assert_eq!(
        count(admin, "release_rollback").await,
        1,
        "L12: one proposal"
    );
    let rollback: Uuid = sqlx::query_scalar("SELECT run_id FROM olympus.release_rollback")
        .fetch_one(admin)
        .await
        .expect("the rollback run");
    let rollback = RunId(rollback);

    let engine = PgExecution::new(slice.db.app.clone(), clock.clone());
    let claim = within(
        "the claim of the rollback approval",
        engine.claim_next("rollback-worker", &ClaimConfig::default()),
    )
    .await
    .expect("claim")
    .expect("L12: the rollback approval is ready");
    assert_eq!(
        (claim.run_id, claim.node_key.as_str()),
        (rollback, "approval"),
        "L12"
    );
    engine.begin_wait(&claim).await.expect("begin the wait");
    let waiting = format!(
        "step WHERE run_id = '{rollback}' AND node_key = 'approval' AND status = 'waiting'"
    );
    assert_eq!(
        count(admin, &waiting).await,
        1,
        "L12: it waits for the owner"
    );
    for table in ["approval", "release_approval", "operation"] {
        let of_rollback = format!("{table} WHERE run_id = '{rollback}'");
        assert_eq!(count(admin, &of_rollback).await, 0, "L12: {of_rollback}");
    }
    assert_eq!(
        approved.dispatcher.requests().len(),
        1,
        "L12: no new dispatch"
    );

    let request = ClaimRequest {
        image_digest: d0(),
        live_digest: Some(d1()),
        ..claim_request(approved.approval_id, &approved.subject, "702")
    };
    let refused = approvals
        .claim(&deploy_caller(slice.project), request)
        .await;
    assert!(
        matches!(
            refused,
            Err(GuardError::Denied(ClaimDenial::DigestMismatch))
        ),
        "L13: the deploy approval cannot roll back: {refused:?}"
    );
    let refused = approve_release(
        &slice.db.app,
        clock,
        slice.project,
        rollback,
        approved.subject.clone(),
    )
    .await;
    assert!(
        matches!(
            refused,
            Err(SignalError::Denied(ApprovalDenial::SubjectMismatch))
        ),
        "L13: the deploy subject on the rollback run: {refused:?}"
    );
    let actions: Vec<String> =
        sqlx::query_scalar("SELECT action::text FROM olympus.release_approval")
            .fetch_all(admin)
            .await
            .expect("the actions");
    assert_eq!(actions, ["deploy"], "L13: one approval, of the deploy");
    assert_eq!(approved.dispatcher.requests().len(), 1, "L13: one dispatch");

    assert_production_only(slice, run, rollback).await;
    print_ids(slice, run, approved.approval_id).await;
}

/// L14: no staging target and no write outside the fixture repository.
async fn assert_production_only(slice: &Slice, run: RunId, rollback: RunId) {
    let targets = format!(
        "release_target WHERE project_id = '{}'",
        slice.project.as_uuid()
    );
    assert_eq!(count(&slice.db.admin, &targets).await, 1, "L14: one target");
    for run in [run, rollback] {
        let (route, graph): (String, String) = sqlx::query_as(
            "SELECT r.route::text, w.graph::text FROM olympus.run r \
             JOIN olympus.workflow_revision w ON w.id = r.workflow_revision_id WHERE r.id = $1",
        )
        .bind(run.as_uuid())
        .fetch_one(&slice.db.admin)
        .await
        .expect("the route and the graph");
        assert!(route.contains("production_only"), "L14: {route}");
        assert!(graph.contains("\"deploy\""), "L14: {graph}");
        assert!(
            !route.contains("staging") && !graph.contains("staging"),
            "L14: no staging in {route} {graph}"
        );
    }
    let dispatches = slice.world.github().dispatches();
    assert!(
        !dispatches.is_empty()
            && dispatches
                .iter()
                .all(|dispatch| dispatch.workflow == "candidate-build.yml"),
        "L14: only the candidate build is dispatched: {dispatches:?}"
    );
    let calls = slice.world.github().calls();
    assert!(
        calls.iter().all(|call| call.repository == REPOSITORY),
        "L14: {calls:?}"
    );
}

/// The ids of the evidence packet.
async fn print_ids(slice: &Slice, run: RunId, approval: Uuid) {
    let (candidate, operation): (Uuid, Uuid) = sqlx::query_as(
        "SELECT c.id, o.id FROM olympus.release_candidate c \
         JOIN olympus.operation o ON o.run_id = c.run_id WHERE c.run_id = $1 AND o.kind = 'deploy'",
    )
    .bind(run.as_uuid())
    .fetch_one(&slice.db.admin)
    .await
    .expect("the ids");
    // reason: the card asks for the ids in the evidence packet
    #[allow(clippy::print_stdout)]
    {
        println!(
            "lifecycle run={} candidate={candidate} approval={approval} operation={operation}",
            run.as_uuid()
        );
    }
}
