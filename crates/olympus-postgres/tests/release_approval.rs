//! constant-learning-poc T5, AC-05: the approval record, its operation and its claim in PostgreSQL.
// reason: test code may read the wall clock and serve a fake issuer
#![allow(clippy::disallowed_methods)]

use std::{sync::Arc, time::Duration};

use chrono::{SubsecRound, TimeDelta, Utc};
use olympus_app::release::approval::{GuardError, ReleaseApproval};
use olympus_domain::{
    clock::Clock,
    domain::actor::Actor,
    ids::{ProjectId, RunId},
    release::{EvidenceKind, approval::ClaimDenial},
    workflow::signals::SignalOutcome,
};
use olympus_postgres::{release::PgReleaseApproval, workflow::cancel::cancel_run};
use olympus_testkit::{
    ManualClock, TestDb,
    release::{
        advance_to_approval, approve_release, candidate_subject, claim_request, deploy_caller,
        record_producer_evidence, release_digest, release_project, seed_qualified_candidate,
        seed_release_target, start_release_run,
    },
};
use serde_json::{Value, json};
use tokio::task::JoinSet;
use uuid::Uuid;

struct World {
    db: TestDb,
    clock: Arc<ManualClock>,
    port: PgReleaseApproval,
    project: ProjectId,
    run: RunId,
}

/// A run whose `approval` step waits; governed projects have a target and a qualified candidate.
async fn world_of(governed: bool) -> World {
    let db = TestDb::fresh().await;
    let clock = Arc::new(ManualClock::new(Utc::now().trunc_subsecs(0)));
    let project = release_project(&db, &clock, "constant-learning").await;
    if governed {
        seed_release_target(&db, project).await;
    }
    let run = start_release_run(&db, &clock, project, "REL-1").await;
    advance_to_approval(&db, &clock, run).await;
    if governed {
        seed_qualified_candidate(
            &db.app,
            &db.admin,
            clock.clone(),
            project,
            run,
            &release_digest('1'),
        )
        .await;
    }
    let port = PgReleaseApproval::new(db.app.clone(), clock.clone());
    World {
        db,
        clock,
        port,
        project,
        run,
    }
}

async fn world() -> World {
    world_of(true).await
}

impl World {
    async fn subject(&self) -> Value {
        candidate_subject(&self.db.app, self.clock.clone(), self.project, self.run).await
    }

    async fn approve(&self) -> (Uuid, Value) {
        let subject = self.subject().await;
        let outcome = approve_release(
            &self.db.app,
            &self.clock,
            self.project,
            self.run,
            subject.clone(),
        )
        .await
        .expect("approve");
        assert!(matches!(outcome, SignalOutcome::Recorded { .. }));
        let id = sqlx::query_scalar("SELECT approval_id FROM olympus.release_approval")
            .fetch_one(&self.db.admin)
            .await
            .expect("one release approval");
        (id, subject)
    }

    async fn claim(&self, id: Uuid, subject: &Value) -> Result<bool, GuardError> {
        self.port
            .claim(
                &deploy_caller(self.project),
                claim_request(id, subject, "100"),
            )
            .await
            .map(|claimed| claimed.already)
    }

    async fn count(&self, table: &str) -> i64 {
        sqlx::query_scalar(&format!("SELECT count(*) FROM olympus.{table}"))
            .fetch_one(&self.db.admin)
            .await
            .expect("count")
    }

    async fn deploy_operations(&self) -> Vec<(String, String, Value)> {
        sqlx::query_as(
            "SELECT operation_key, state::text, request FROM olympus.operation WHERE kind = 'deploy'",
        )
        .fetch_all(&self.db.admin)
        .await
        .expect("operations")
    }

    async fn step_status(&self, node: &str) -> String {
        sqlx::query_scalar(
            "SELECT status::text FROM olympus.step WHERE run_id = $1 AND node_key = $2",
        )
        .bind(self.run.as_uuid())
        .bind(node)
        .fetch_one(&self.db.admin)
        .await
        .expect("step")
    }
}

#[tokio::test]
async fn ungoverned_project_approves_without_release_record() {
    let world = world_of(false).await;
    let outcome = approve_release(
        &world.db.app,
        &world.clock,
        world.project,
        world.run,
        json!({}),
    )
    .await
    .expect("approve");
    assert!(matches!(
        outcome,
        SignalOutcome::Recorded { consumed: true, .. }
    ));
    assert_eq!(world.count("approval").await, 1);
    assert_eq!(world.count("release_approval").await, 0);
    assert!(world.deploy_operations().await.is_empty());
    assert_eq!(world.step_status("approval").await, "succeeded");
}

#[tokio::test]
async fn approval_and_operation_commit_together() {
    let world = world().await;
    let (id, subject) = world.approve().await;
    assert_eq!(world.count("approval").await, 1);
    assert_eq!(world.count("release_approval").await, 1);
    let key = format!("{}:deploy:0", world.run);
    let operations = world.deploy_operations().await;
    assert_eq!(operations.len(), 1, "{operations:?}");
    let (operation_key, state, request) = &operations[0];
    assert_eq!((operation_key, state.as_str()), (&key, "reserved"));
    let mut expected = subject.clone();
    expected["approval_id"] = json!(id);
    expected["target_revision"] = Value::Null;
    assert_eq!(request, &expected);
    let (stored_key, seconds): (String, i64) = sqlx::query_as(
        "SELECT operation_key, extract(epoch FROM expires_at - decided_at)::bigint FROM olympus.release_approval",
    )
    .fetch_one(&world.db.admin)
    .await
    .expect("release approval");
    assert_eq!((stored_key, seconds), (key, 1800));
}

#[tokio::test]
async fn failed_release_insert_rolls_back_everything() {
    let world = world().await;
    for statement in [
        "CREATE FUNCTION olympus.fail_release() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'injected'; END $$",
        "CREATE TRIGGER fail_release BEFORE INSERT ON olympus.release_approval FOR EACH ROW EXECUTE FUNCTION olympus.fail_release()",
    ] {
        sqlx::query(statement)
            .execute(&world.db.admin)
            .await
            .expect("install the failing trigger");
    }
    let result = approve_release(
        &world.db.app,
        &world.clock,
        world.project,
        world.run,
        world.subject().await,
    )
    .await;
    assert!(result.is_err(), "{result:?}");
    for table in ["signal", "approval", "release_approval"] {
        assert_eq!(world.count(table).await, 0, "{table}");
    }
    assert!(world.deploy_operations().await.is_empty());
    assert_eq!(world.step_status("approval").await, "waiting");
    assert_eq!(world.step_status("deploy").await, "pending");
}

#[tokio::test]
async fn release_rows_are_append_only() {
    let world = world().await;
    let (id, subject) = world.approve().await;
    assert!(!world.claim(id, &subject).await.expect("claim"));
    for statement in [
        "UPDATE olympus.release_approval SET target = 'other'",
        "DELETE FROM olympus.release_approval",
        "UPDATE olympus.release_approval_event SET actor = 'other'",
        "DELETE FROM olympus.release_approval_event",
    ] {
        let error = sqlx::query(statement)
            .execute(&world.db.app)
            .await
            .expect_err(statement);
        let code = error
            .as_database_error()
            .and_then(|e| e.code())
            .expect("a database error");
        assert_eq!(code, "42501", "{statement}");
    }
}

#[tokio::test]
async fn concurrent_approvals_create_one_record() {
    let world = world().await;
    let subject = world.subject().await;
    let mut approvals = JoinSet::new();
    for _ in 0..8 {
        let (app, clock, subject) = (world.db.app.clone(), world.clock.clone(), subject.clone());
        let (project, run) = (world.project, world.run);
        approvals.spawn(async move {
            approve_release(&app, &clock, project, run, subject)
                .await
                .expect("approve")
        });
    }
    let outcomes = tokio::time::timeout(Duration::from_secs(30), approvals.join_all())
        .await
        .expect("all approvals answer");
    let recorded = outcomes
        .iter()
        .filter(|o| matches!(o, SignalOutcome::Recorded { .. }))
        .count();
    let duplicate = outcomes
        .iter()
        .filter(|o| matches!(o, SignalOutcome::Duplicate { .. }))
        .count();
    assert_eq!((recorded, duplicate), (1, 7), "{outcomes:?}");
    assert_eq!(world.count("approval").await, 1);
    assert_eq!(world.count("release_approval").await, 1);
    assert_eq!(world.deploy_operations().await.len(), 1);
}

#[tokio::test]
async fn claim_at_1800_seconds_is_valid() {
    let world = world().await;
    let (id, subject) = world.approve().await;
    world.clock.advance(TimeDelta::seconds(1800));
    assert!(!world.claim(id, &subject).await.expect("claim"));
    assert_eq!(world.deploy_operations().await[0].1, "dispatched");
}

#[tokio::test]
async fn claim_after_1801_seconds_is_expired() {
    let world = world().await;
    let (id, subject) = world.approve().await;
    world.clock.advance(TimeDelta::seconds(1801));
    let result = world.claim(id, &subject).await;
    assert!(
        matches!(result, Err(GuardError::Denied(ClaimDenial::Expired))),
        "{result:?}"
    );
    assert_eq!(world.deploy_operations().await[0].1, "reserved");
    assert_eq!(world.count("release_approval_event").await, 0);
}

#[tokio::test]
async fn new_evidence_after_approval_denies_claim() {
    let world = world().await;
    let (id, subject) = world.approve().await;
    record_producer_evidence(
        &world.db.app,
        world.clock.clone(),
        world.project,
        world.run,
        EvidenceKind::Tests,
        &release_digest('1'),
        2,
    )
    .await;
    let result = world.claim(id, &subject).await;
    assert!(
        matches!(result, Err(GuardError::Denied(ClaimDenial::Superseded))),
        "{result:?}"
    );
    assert_eq!(world.deploy_operations().await[0].1, "reserved");
}

#[tokio::test]
async fn cancelled_run_cannot_be_claimed() {
    let world = world().await;
    let (id, subject) = world.approve().await;
    cancel_run(
        &world.db.app,
        world.clock.as_ref() as &dyn Clock,
        world.run,
        &Actor::System,
        "no longer wanted",
    )
    .await
    .expect("cancel");
    let status: String = sqlx::query_scalar("SELECT status::text FROM olympus.run WHERE id = $1")
        .bind(world.run.as_uuid())
        .fetch_one(&world.db.admin)
        .await
        .expect("run");
    assert_eq!(status, "cancelled");
    let result = world.claim(id, &subject).await;
    assert!(
        matches!(result, Err(GuardError::Denied(ClaimDenial::Revoked))),
        "{result:?}"
    );
}

/// Fails one row as the engine would, leaving the operation unended, and claims.
async fn assert_claim_refused_after(statement: &str) {
    let world = world().await;
    let (id, subject) = world.approve().await;
    let failed = sqlx::query(statement)
        .bind(world.run.as_uuid())
        .execute(&world.db.admin)
        .await
        .expect("fail the row");
    assert_eq!(failed.rows_affected(), 1);
    let result = world.claim(id, &subject).await;
    assert!(
        matches!(result, Err(GuardError::Denied(ClaimDenial::Revoked))),
        "{result:?}"
    );
    assert_eq!(world.deploy_operations().await[0].1, "reserved");
    assert_eq!(world.count("release_approval_event").await, 0);
}

#[tokio::test]
async fn failed_run_cannot_be_claimed() {
    assert_claim_refused_after("UPDATE olympus.run SET status = 'failed' WHERE id = $1").await;
}

#[tokio::test]
async fn failed_deploy_step_cannot_be_claimed() {
    assert_claim_refused_after(
        "UPDATE olympus.step SET status = 'failed' WHERE run_id = $1 AND node_key = 'deploy'",
    )
    .await;
}
