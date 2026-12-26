//! constant-learning-poc T5, AC-05: the `deploy` step dispatches an approved release at most once.
// reason: test code may read the wall clock and serve a fake issuer
#![allow(clippy::disallowed_methods)]

use std::{sync::Arc, time::Duration};

use chrono::{DateTime, SubsecRound, TimeDelta, Utc};
use olympus_app::{
    execution::{Claim, StepEngine, WorkQueue},
    release::{
        approval::{ReleaseApproval, ReportOutcome},
        dispatch::DispatchTargets,
    },
};
use olympus_domain::{
    clock::Clock,
    ids::{ProjectId, RunId},
};
use olympus_orchestrator::{
    dispatch::{StepExecutor, StepReceiptBody},
    release::deploy::DeployExecutor,
};
use olympus_postgres::{
    PgExecution,
    release::PgReleaseApproval,
    storage::claims::ClaimConfig,
    workflow::receipts::{FailureClass, StepResult},
};
use olympus_testkit::{
    ManualClock, TestDb,
    release::{
        FakeDispatcher, advance_to_approval, approve_release, candidate_subject, claim_request,
        deploy_caller, release_digest, release_project, report_request, seed_qualified_candidate,
        seed_release_target, start_release_run,
    },
};
use serde_json::{Value, json};
use uuid::Uuid;

/// How long a test waits for a state before it fails.
const DEADLINE: Duration = Duration::from_secs(20);

struct World {
    db: TestDb,
    clock: Arc<ManualClock>,
    port: Arc<PgReleaseApproval>,
    dispatcher: Arc<FakeDispatcher>,
    project: ProjectId,
    run: RunId,
}

/// A run with an approved `approval` step. Only a governed project gets a release record.
async fn world_of(governed: bool) -> World {
    let db = TestDb::fresh().await;
    let clock = Arc::new(ManualClock::new(Utc::now().trunc_subsecs(0)));
    let project = release_project(&db, &clock, "constant-learning").await;
    if governed {
        seed_release_target(&db, project).await;
    }
    let run = start_release_run(&db, &clock, project, "REL-1").await;
    advance_to_approval(&db, &clock, run).await;
    let subject = if governed {
        seed_qualified_candidate(
            &db.app,
            &db.admin,
            clock.clone(),
            project,
            run,
            &release_digest('1'),
        )
        .await;
        candidate_subject(&db.app, clock.clone(), project, run).await
    } else {
        json!({})
    };
    approve_release(&db.app, &clock, project, run, subject)
        .await
        .expect("approve");
    let port = Arc::new(PgReleaseApproval::new(db.app.clone(), clock.clone()));
    World {
        db,
        clock,
        port,
        dispatcher: Arc::new(FakeDispatcher::default()),
        project,
        run,
    }
}

async fn world() -> World {
    world_of(true).await
}

impl World {
    /// Claims the `deploy` step and reserves its operation, as the dispatcher loop does.
    async fn claim_deploy(&self) -> Claim {
        let engine = PgExecution::new(self.db.app.clone(), self.clock.clone());
        let claim = engine
            .claim_next("deploy-worker", &ClaimConfig::default())
            .await
            .expect("claim")
            .expect("the deploy step is ready");
        assert_eq!(claim.node_key, "deploy");
        engine
            .reserve_operation(&claim)
            .await
            .expect("reserve the operation");
        claim
    }

    fn executor(&self, wait: Duration) -> DeployExecutor {
        DeployExecutor {
            dispatcher: self.dispatcher.clone(),
            operations: self.port.clone(),
            poll: Duration::from_millis(10),
            wait,
        }
    }

    async fn execute(&self, claim: &Claim, wait: Duration) -> StepReceiptBody {
        tokio::time::timeout(DEADLINE, self.executor(wait).execute(claim))
            .await
            .expect("the executor returns in time")
    }

    async fn state(&self) -> String {
        sqlx::query_scalar(
            "SELECT state::text FROM olympus.operation WHERE run_id = $1 AND kind = 'deploy'",
        )
        .bind(self.run.as_uuid())
        .fetch_one(&self.db.admin)
        .await
        .expect("one deploy operation")
    }

    async fn wait_for_state(&self, expected: &str) {
        tokio::time::timeout(DEADLINE, async {
            while self.state().await != expected {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("the operation never became {expected}"));
    }

    async fn approval(&self) -> (Uuid, Value) {
        let (id, target, image_digest, source_sha): (Uuid, String, String, String) =
            sqlx::query_as("SELECT approval_id, target, image_digest, source_sha FROM olympus.release_approval")
                .fetch_one(&self.db.admin)
                .await
                .expect("release approval");
        (
            id,
            json!({"target":target,"image_digest":image_digest,"source_sha":source_sha}),
        )
    }

    /// The Helios guard: claims as workflow run 4242 and reports a healthy rollout.
    async fn confirm(&self) {
        let (id, subject) = self.approval().await;
        let caller = deploy_caller(self.project);
        self.port
            .claim(&caller, claim_request(id, &subject, "4242"))
            .await
            .expect("claim the approval");
        let report = report_request(
            &format!("{}:deploy:0", self.run),
            "4242",
            &release_digest('1'),
            self.clock.now(),
        );
        let outcome = self.port.report(&caller, report).await.expect("report");
        assert!(matches!(outcome, ReportOutcome::Confirmed));
    }
}

#[track_caller]
fn assert_failed(body: &StepReceiptBody, expected: FailureClass) {
    let StepResult::Failed { class, .. } = &body.result else {
        panic!("expected a failure, got {:?}", body.result);
    };
    assert_eq!(
        std::mem::discriminant(class),
        std::mem::discriminant(&expected),
        "{:?}",
        body.result
    );
}

#[track_caller]
fn assert_refused(body: &StepReceiptBody, expected: &str) {
    assert_failed(body, FailureClass::Permanent);
    let StepResult::Failed { message, .. } = &body.result else {
        unreachable!("asserted to be a failure");
    };
    assert_eq!(message, expected);
}

#[tokio::test]
async fn no_release_approval_never_dispatches() {
    let world = world_of(false).await;
    let claim = world.claim_deploy().await;
    let body = world.execute(&claim, Duration::from_millis(50)).await;
    assert_refused(&body, "approval_missing");
    assert!(world.dispatcher.requests().is_empty());
}

#[tokio::test]
async fn dispatches_once_and_succeeds_on_confirm() {
    let world = world().await;
    let claim = world.claim_deploy().await;
    let executor = world.executor(DEADLINE);
    let confirm = async {
        world.wait_for_state("dispatched").await;
        world.confirm().await;
    };
    let (body, ()) = tokio::time::timeout(DEADLINE * 2, async {
        tokio::join!(executor.execute(&claim), confirm)
    })
    .await
    .expect("the executor returns in time");
    assert!(
        matches!(body.result, StepResult::Succeeded),
        "{:?}",
        body.result
    );
    let (id, subject) = world.approval().await;
    let text = |key: &str| subject[key].as_str().expect("value").to_owned();
    assert_eq!(
        world.dispatcher.requests(),
        [(text("target"), text("image_digest"), text("source_sha"), id)]
    );
    let again = world.execute(&claim, Duration::from_millis(50)).await;
    assert!(matches!(again.result, StepResult::Succeeded));
    assert_eq!(world.dispatcher.requests().len(), 1);
}

#[tokio::test]
async fn unknown_then_retry_reconciles_without_second_dispatch() {
    let world = world().await;
    let claim = world.claim_deploy().await;
    world.dispatcher.lose_next_answer();
    let first = world.execute(&claim, Duration::from_millis(50)).await;
    assert_failed(&first, FailureClass::Transient);
    assert_eq!(world.state().await, "uncertain");

    world.dispatcher.set_run("4242");
    let second = world.execute(&claim, Duration::from_millis(50)).await;
    assert_failed(&second, FailureClass::Transient);
    assert_eq!(world.state().await, "dispatched");
    assert_eq!(world.dispatcher.find_calls(), 1);
    assert_eq!(world.dispatcher.requests().len(), 1);
}

#[tokio::test]
async fn restart_does_not_redispatch() {
    let world = world().await;
    let claim = world.claim_deploy().await;
    let first = world.execute(&claim, Duration::from_millis(50)).await;
    assert_failed(&first, FailureClass::Transient);
    // A new executor, as after a restart, only watches the dispatched operation.
    let second = world.execute(&claim, Duration::from_millis(50)).await;
    assert_failed(&second, FailureClass::Transient);
    assert_eq!(world.dispatcher.requests().len(), 1);
    world.confirm().await;
    let third = world.execute(&claim, Duration::from_millis(50)).await;
    assert!(
        matches!(third.result, StepResult::Succeeded),
        "{:?}",
        third.result
    );
    assert_eq!(world.dispatcher.requests().len(), 1);
}

#[tokio::test]
async fn deadline_is_transient_and_keeps_dispatched() {
    let world = world().await;
    let claim = world.claim_deploy().await;
    let body = world.execute(&claim, Duration::from_millis(50)).await;
    assert_failed(&body, FailureClass::Transient);
    assert_eq!(world.state().await, "dispatched");
    assert_eq!(world.dispatcher.requests().len(), 1);
}

#[tokio::test]
async fn rejected_dispatch_is_permanent() {
    let world = world().await;
    let claim = world.claim_deploy().await;
    world.dispatcher.reject_next();
    let body = world.execute(&claim, Duration::from_millis(50)).await;
    assert_failed(&body, FailureClass::Permanent);
    assert_eq!(world.state().await, "failed");
    let again = world.execute(&claim, Duration::from_millis(50)).await;
    assert_failed(&again, FailureClass::Permanent);
    assert_eq!(world.dispatcher.requests().len(), 1);
}

#[tokio::test]
async fn expired_approval_is_not_dispatched() {
    let world = world().await;
    let claim = world.claim_deploy().await;
    world.clock.advance(TimeDelta::seconds(1801));
    let body = world.execute(&claim, Duration::from_millis(50)).await;
    assert_refused(&body, "approval_not_claimable");
    assert!(world.dispatcher.requests().is_empty());
}

#[tokio::test]
async fn operation_is_uncertain_while_dispatching() {
    let world = world().await;
    let claim = world.claim_deploy().await;
    world.dispatcher.observe_operations(world.db.admin.clone());
    world.execute(&claim, Duration::from_millis(50)).await;
    assert_eq!(world.dispatcher.states_at_dispatch(), ["uncertain"]);
    assert_eq!(world.state().await, "dispatched");
}

#[tokio::test]
async fn uncertain_without_a_run_is_sent_again_while_claimable() {
    let world = world().await;
    let claim = world.claim_deploy().await;
    world.dispatcher.lose_next_answer();
    world.execute(&claim, Duration::from_millis(50)).await;
    assert_eq!(world.state().await, "uncertain");

    world.clock.advance(TimeDelta::seconds(60));
    world.execute(&claim, Duration::from_millis(50)).await;
    assert_eq!(world.dispatcher.find_calls(), 1);
    let requests = world.dispatcher.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0], requests[1]);
    assert_eq!(world.state().await, "dispatched");
}

/// GitHub may list a new run late, so no resend happens at once (AC-11).
#[tokio::test]
async fn recent_uncertain_without_a_run_is_not_sent_again() {
    let world = world().await;
    let claim = world.claim_deploy().await;
    world.dispatcher.lose_next_answer();
    world.execute(&claim, Duration::from_millis(50)).await;
    for elapsed in [0, 59] {
        world.clock.advance(TimeDelta::seconds(elapsed));
        let body = world.execute(&claim, Duration::from_millis(50)).await;
        assert_failed(&body, FailureClass::Transient);
        assert_eq!(
            world.dispatcher.requests().len(),
            1,
            "after {elapsed} s: the run may not be listed yet"
        );
        assert_eq!(world.state().await, "uncertain");
    }
}

#[tokio::test]
async fn rollback_operation_loads_and_dispatches() {
    let world = world().await;
    let claim = world.claim_deploy().await;
    let operation: Uuid = sqlx::query_scalar(
        "UPDATE olympus.operation SET kind = 'rollback' WHERE run_id = $1 AND kind = 'deploy' RETURNING id",
    )
    .bind(world.run.as_uuid())
    .fetch_one(&world.db.admin)
    .await
    .expect("turn the operation into a rollback");
    let body = world.execute(&claim, Duration::from_millis(50)).await;
    assert_eq!(
        world.dispatcher.requests().len(),
        1,
        "a rollback operation is dispatched: {:?}",
        body.result
    );
    let state: String =
        sqlx::query_scalar("SELECT state::text FROM olympus.operation WHERE id = $1")
            .bind(operation)
            .fetch_one(&world.db.admin)
            .await
            .expect("the rollback operation");
    assert_eq!(state, "dispatched");
}

#[tokio::test]
async fn target_reads_the_approval_and_release_target() {
    let world = world().await;
    let (id, subject) = world.approval().await;
    let decided_at: DateTime<Utc> = sqlx::query_scalar(
        "SELECT decided_at FROM olympus.release_approval WHERE approval_id = $1",
    )
    .bind(id)
    .fetch_one(&world.db.admin)
    .await
    .expect("the decision time");
    let target = world
        .port
        .target(id)
        .await
        .expect("read the target")
        .expect("the approval has a release target");
    assert_eq!(target.repository, "HeliosPersonal/infrastructure-helios");
    assert_eq!(target.workflow_path, ".github/workflows/olympus-deploy.yml");
    assert_eq!(target.decided_at, decided_at);
    assert_eq!(target.request.approval_id, id);
    assert_eq!(
        json!({
            "target": target.request.target,
            "image_digest": target.request.image_digest,
            "source_sha": target.request.source_sha,
        }),
        subject
    );
    let unknown = world.port.target(Uuid::from_u128(1)).await;
    assert!(unknown.expect("read an unknown approval").is_none());
}
