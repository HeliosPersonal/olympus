//! A production release of digest `1` over digest `2`, and the observation loop that watches it.

use std::{future::Future, sync::Arc, time::Duration};

use async_trait::async_trait;
use chrono::{DateTime, Duration as TimeDelta, SubsecRound, Utc};
use olympus_app::release::{
    approval::{ClaimRequest, ReleaseApproval},
    observe::{ObservationSource, RawSample, SampleKind, SourceError, SourceQuery},
};
use olympus_domain::{
    clock::Clock,
    domain::actor::Actor,
    ids::{ProjectId, RunId},
};
use olympus_orchestrator::observe::tick;
use olympus_postgres::{
    release::{PgReleaseApproval, observe::PgReleaseObservations},
    storage::claims::{ClaimConfig, ClaimRef, claim_next},
    workflow::receipts::{StepReceipt, StepResult, commit_result},
};
use olympus_testkit::{
    ManualClock, TestDb, new_id,
    release::{
        FakeDispatcher, advance_to_approval, approve_release, candidate_subject, claim_request,
        deploy_caller, release_digest, release_project, report_request, seed_qualified_candidate,
        seed_release_target, start_release_run,
    },
};
use serde_json::json;
use uuid::Uuid;

pub const TARGET: &str = "constant-learning-production";

pub fn current() -> String {
    release_digest('1')
}

pub fn previous() -> String {
    release_digest('2')
}

pub fn previous_sha() -> String {
    "b".repeat(40)
}

/// Waits for `work` and fails after 20 s.
pub async fn within<T>(work: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(20), work)
        .await
        .expect("deadline of 20 s exceeded")
}

/// The released image restarted twice within the window.
struct Restarting(DateTime<Utc>);

#[async_trait]
impl ObservationSource for Restarting {
    async fn fetch(&self, query: &SourceQuery) -> Result<Vec<RawSample>, SourceError> {
        Ok([(60, 0.0), (120, 2.0)]
            .into_iter()
            .map(|(seconds, value)| RawSample {
                kind: SampleKind::Restarts,
                observed_at: self.0 + TimeDelta::seconds(seconds),
                value,
                namespace: query.namespace.clone(),
                deployment: query.deployment.clone(),
                series: "constant-learning-7d9f-abc/app".into(),
                image_digest: Some(current()),
            })
            .collect())
    }
}

pub struct World {
    pub db: TestDb,
    pub clock: Arc<ManualClock>,
    pub project: ProjectId,
    pub approvals: Arc<PgReleaseApproval>,
    pub dispatcher: Arc<FakeDispatcher>,
    observations: PgReleaseObservations,
    rolled_out: DateTime<Utc>,
}

/// A confirmed release of [`current`] over [`previous`], with its deploy step completed.
pub async fn world() -> World {
    let db = TestDb::fresh().await;
    let clock = Arc::new(ManualClock::new(Utc::now().trunc_subsecs(0)));
    let project = release_project(&db, &clock, "constant-learning").await;
    seed_release_target(&db, project).await;
    sqlx::query("UPDATE olympus.release_target SET base_digest = $1")
        .bind(previous())
        .execute(&db.admin)
        .await
        .expect("the live digest");
    let approvals = Arc::new(PgReleaseApproval::new(db.app.clone(), clock.clone()));
    let observations = PgReleaseObservations::new(db.app.clone(), clock.clone());
    let rolled_out = clock.now();
    let world = World {
        db,
        clock,
        project,
        approvals,
        dispatcher: Arc::new(FakeDispatcher::default()),
        observations,
        rolled_out,
    };
    world.deploy().await;
    world
}

impl World {
    async fn deploy(&self) {
        let (db, clock) = (&self.db, &self.clock);
        let run = start_release_run(db, clock, self.project, "REL-1").await;
        advance_to_approval(db, clock, run).await;
        seed_qualified_candidate(
            &db.app,
            &db.admin,
            clock.clone(),
            self.project,
            run,
            &current(),
        )
        .await;
        let subject = candidate_subject(&db.app, clock.clone(), self.project, run).await;
        approve_release(&db.app, clock, self.project, run, subject.clone())
            .await
            .expect("approve the release");
        let approval = self.approval_of(run).await;
        let request = ClaimRequest {
            live_digest: Some(previous()),
            ..claim_request(approval, &subject, "700")
        };
        let claimed = self
            .approvals
            .claim(&deploy_caller(self.project), request)
            .await
            .expect("claim the deploy");
        let report = report_request(&claimed.operation_key, "700", &current(), self.clock_now());
        self.approvals
            .report(&deploy_caller(self.project), report)
            .await
            .expect("report the deploy");
        self.drain().await;
    }

    /// Completes every ready step, so that the next claim belongs to the next run.
    async fn drain(&self) {
        let (db, clock) = (&self.db, &self.clock);
        for _ in 0..10 {
            let claim = claim_next(&db.app, clock.as_ref(), "drain", &ClaimConfig::default())
                .await
                .expect("claim");
            let Some(claim) = claim else { return };
            let receipt = StepReceipt {
                claim: ClaimRef {
                    step_id: claim.step_id,
                    fencing_token: claim.fencing_token,
                },
                result: StepResult::Succeeded,
                artifacts: Vec::new(),
                detail: json!({}),
            };
            commit_result(&db.app, clock.as_ref(), &Actor::System, receipt)
                .await
                .expect("commit");
        }
        panic!("the run never ran out of ready steps");
    }

    pub fn clock_now(&self) -> DateTime<Utc> {
        self.clock.now()
    }

    /// One tick of the observation loop.
    pub async fn tick(&self) {
        let source = Restarting(self.rolled_out);
        within(tick(&self.observations, Some(&source), self.clock.as_ref()))
            .await
            .expect("tick");
    }

    /// The release regresses 200 s into its window and the tick closes it as a finding.
    pub async fn fail_and_tick(&self) {
        self.clock.set(self.rolled_out + TimeDelta::seconds(200));
        self.tick().await;
        let findings = self
            .count_where("release_observation WHERE status = 'finding'")
            .await;
        assert_eq!(findings, 1);
    }

    /// The owner's compatibility statement, written as the statement route stores it.
    pub async fn record_statement(&self) -> Uuid {
        let migrated: bool = sqlx::query_scalar(
            "SELECT to_regclass('olympus.release_rollback_statement') IS NOT NULL",
        )
        .fetch_one(&self.db.admin)
        .await
        .expect("look up the table");
        assert!(
            migrated,
            "migration 3800_release_rollback.sql is not applied"
        );
        let id = new_id();
        sqlx::query("INSERT INTO olympus.release_rollback_statement (id, project_id, target_id, from_digest, to_digest, to_source_sha, migrations_added, infisical_compatible, evidence, recorded_by, recorded_at) SELECT $1, project_id, id, $2, $3, $4, 0, true, 'restore drill', 'owner', $5 FROM olympus.release_target")
            .bind(id)
            .bind(current())
            .bind(previous())
            .bind(previous_sha())
            .bind(self.clock_now())
            .execute(&self.db.app)
            .await
            .expect("record the statement");
        id
    }

    /// The only rollback run, which the tick must have prepared.
    pub async fn rollback_run(&self) -> RunId {
        let runs: Vec<Uuid> = sqlx::query_scalar("SELECT run_id FROM olympus.release_rollback")
            .fetch_all(&self.db.admin)
            .await
            .expect("the rollback rows");
        let [run] = runs.as_slice() else {
            panic!("the tick prepares one rollback run: {runs:?}");
        };
        RunId(*run)
    }

    pub async fn approval_of(&self, run: RunId) -> Uuid {
        sqlx::query_scalar("SELECT approval_id FROM olympus.release_approval WHERE run_id = $1")
            .bind(run.as_uuid())
            .fetch_one(&self.db.admin)
            .await
            .expect("one approval of the run")
    }

    pub async fn live_digest(&self) -> String {
        sqlx::query_scalar("SELECT base_digest FROM olympus.release_target")
            .fetch_one(&self.db.admin)
            .await
            .expect("the live digest")
    }

    pub async fn count_where(&self, from: &str) -> i64 {
        sqlx::query_scalar(&format!("SELECT count(*) FROM olympus.{from}"))
            .fetch_one(&self.db.admin)
            .await
            .expect("count rows")
    }

    pub async fn count(&self, table: &str) -> i64 {
        self.count_where(table).await
    }

    pub async fn count_of(&self, table: &str, run: RunId) -> i64 {
        self.count_where(&format!("{table} WHERE run_id = '{run}'"))
            .await
    }
}
