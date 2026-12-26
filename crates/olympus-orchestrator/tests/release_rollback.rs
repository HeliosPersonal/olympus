//! constant-learning-poc T9, AC-09: the tick only proposes a rollback, and an approved one is
//! dispatched once and observed.

// reason: test code may read the wall clock
#![allow(clippy::disallowed_methods)]

#[path = "release_rollback/world.rs"]
mod world;

use std::time::Duration;

use olympus_app::{
    execution::{StepEngine, WorkQueue},
    release::approval::{ClaimRequest, GuardError, ReleaseApproval, ReportOutcome},
};
use olympus_domain::{release::approval::ClaimDenial, workflow::signals::SignalOutcome};
use olympus_orchestrator::{
    dispatch::{StepExecutor, StepReceiptBody},
    release::deploy::DeployExecutor,
};
use olympus_postgres::{PgExecution, storage::claims::ClaimConfig};
use olympus_testkit::release::{
    advance_to_approval, approve_release, claim_request, deploy_caller, release_digest,
    report_request,
};
use serde_json::{Value, json};
use uuid::Uuid;

use world::{TARGET, World, current, previous, previous_sha, within, world};

#[tokio::test]
async fn synthetic_failure_makes_zero_production_actions() {
    let world = world().await;
    let approvals = world.count("release_approval").await;
    let operations = world.count("operation").await;

    world.fail_and_tick().await;
    world.record_statement().await;
    world.tick().await;
    let run = world.rollback_run().await;
    world.tick().await;

    assert_eq!(world.count("release_rollback").await, 1);
    assert_eq!(world.count("release_approval").await, approvals);
    assert_eq!(world.count("operation").await, operations);
    assert_eq!(world.count_of("operation", run).await, 0);
    assert!(world.dispatcher.requests().is_empty());
    assert_eq!(world.live_digest().await, current());
}

async fn execute(world: &World, claim: &olympus_app::execution::Claim) -> StepReceiptBody {
    let executor = DeployExecutor {
        dispatcher: world.dispatcher.clone(),
        operations: world.approvals.clone(),
        poll: Duration::from_millis(10),
        wait: Duration::from_millis(50),
    };
    within(executor.execute(claim)).await
}

#[tokio::test]
async fn replayed_approval_dispatches_once_and_is_observed() {
    let world = world().await;
    world.fail_and_tick().await;
    let statement = world.record_statement().await;
    world.tick().await;
    let run = world.rollback_run().await;
    advance_to_approval(&world.db, &world.clock, run).await;
    let subject = json!({"target":TARGET,"image_digest":previous(),"source_sha":previous_sha(),
        "verification_revision":statement.to_string()});

    for attempt in 0..3 {
        let outcome = approve_release(
            &world.db.app,
            &world.clock,
            world.project,
            run,
            subject.clone(),
        )
        .await
        .expect("the decision is accepted");
        match outcome {
            SignalOutcome::Recorded { .. } => assert_eq!(attempt, 0),
            SignalOutcome::Duplicate { .. } => assert_ne!(attempt, 0),
            SignalOutcome::AlreadySettled => assert_ne!(attempt, 0),
        }
    }

    let engine = PgExecution::new(world.db.app.clone(), world.clock.clone());
    let claim = within(engine.claim_next("deploy-worker", &ClaimConfig::default()))
        .await
        .expect("claim")
        .expect("the rollback deploy step is ready");
    assert_eq!((claim.run_id, claim.node_key.as_str()), (run, "deploy"));
    within(engine.reserve_operation(&claim))
        .await
        .expect("reserve the operation");
    execute(&world, &claim).await;
    execute(&world, &claim).await;
    let approval = world.approval_of(run).await;
    assert_eq!(
        world.dispatcher.requests(),
        [(TARGET.to_owned(), previous(), previous_sha(), approval)]
    );

    let caller = deploy_caller(world.project);
    let request = |workflow_run: &str, live: Option<String>| ClaimRequest {
        live_digest: live,
        ..claim_request(approval, &subject, workflow_run)
    };
    for stale in [None, Some(release_digest('3'))] {
        let refused = world.approvals.claim(&caller, request("4242", stale)).await;
        assert!(
            matches!(
                refused,
                Err(GuardError::Denied(ClaimDenial::TargetRevisionStale))
            ),
            "{refused:?}"
        );
    }
    for _ in 0..2 {
        let claimed = world
            .approvals
            .claim(&caller, request("4242", Some(current())))
            .await
            .expect("the same workflow run claims again");
        assert_eq!(claimed.action, "rollback");
        assert_eq!(claimed.operation_key, format!("{run}:deploy:0"));
    }
    let second = world
        .approvals
        .claim(&caller, request("4343", Some(current())))
        .await;
    assert!(
        matches!(second, Err(GuardError::Denied(ClaimDenial::Consumed))),
        "{second:?}"
    );

    let mut report = report_request(
        &format!("{run}:deploy:0"),
        "4242",
        &previous(),
        world.clock_now(),
    );
    report.observed_generation = 8;
    let outcome = world
        .approvals
        .report(&caller, report)
        .await
        .expect("report the rollback");
    assert_eq!(outcome, ReportOutcome::Confirmed);
    execute(&world, &claim).await;
    world.tick().await;

    assert_eq!(world.dispatcher.requests().len(), 1);
    assert_eq!(world.live_digest().await, previous());
    assert_eq!(world.count("release_rollback").await, 1);
    for table in ["release_approval", "operation", "release_observation"] {
        assert_eq!(world.count_of(table, run).await, 1, "{table}");
    }
    let consumed = world
        .count_where(&format!(
            "release_approval_event WHERE approval_id = '{approval}' AND kind = 'consumed'"
        ))
        .await;
    assert_eq!(consumed, 1);
    let (generation, candidate, digest): (i64, Option<Uuid>, String) = sqlx::query_as(
        "SELECT generation, candidate_id, image_digest FROM olympus.release_observation WHERE run_id = $1",
    )
    .bind(run.as_uuid())
    .fetch_one(&world.db.admin)
    .await
    .expect("the observation of the rollback");
    assert_eq!(
        (generation, candidate, digest),
        (8, None::<Uuid>, previous())
    );
    let action: Value = sqlx::query_scalar(
        "SELECT to_jsonb(action) FROM olympus.release_approval WHERE approval_id = $1",
    )
    .bind(approval)
    .fetch_one(&world.db.admin)
    .await
    .expect("the action");
    assert_eq!(action, "rollback");
}
