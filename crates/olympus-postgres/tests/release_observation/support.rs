//! Fixtures of the post-release observation: approved and reported deployments, their signals and rows.

use std::sync::Arc;

use chrono::{DateTime, Duration, TimeZone, Utc};
use olympus_app::release::{
    approval::{ClaimRequest, GuardError, ReleaseApproval, ReportOutcome, ReportRequest},
    observe::{ObservationView, RawSample, ReleaseObservations, SampleKind},
};
use olympus_domain::ids::{ProjectId, RunId};
use olympus_postgres::release::{PgReleaseApproval, observe::PgReleaseObservations};
use olympus_testkit::{
    ManualClock, TestDb,
    release::{
        advance_to_approval, approve_release, candidate_subject, claim_request, deploy_caller,
        release_digest, release_project, report_request, seed_qualified_candidate,
        seed_release_target, start_release_run,
    },
};
use uuid::Uuid;

pub const NAMESPACE: &str = "apps-production";
pub const DEPLOYMENT: &str = "constant-learning";
/// The window length of AC-08, in seconds.
pub const WINDOW_SECS: i64 = 1800;

/// The clock's start, a fixed instant so the tests never read the wall clock.
pub fn start_time() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 26, 12, 0, 0).unwrap()
}

/// The digest of the first deployed candidate.
pub fn digest() -> String {
    release_digest('1')
}

/// A release run that waits at its approval, and the ports that act on it.
pub struct World {
    pub db: TestDb,
    pub clock: Arc<ManualClock>,
    pub project: ProjectId,
    pub approvals: PgReleaseApproval,
    pub observations: PgReleaseObservations,
}

/// A deployment that the owner approved and the guard claimed.
pub struct Deployed {
    pub operation_key: String,
    pub digest: String,
    pub workflow_run: String,
}

/// A fresh database with a project, its production target and an empty clock.
pub async fn world() -> World {
    let db = TestDb::fresh().await;
    let clock = Arc::new(ManualClock::new(start_time()));
    let project = release_project(&db, &clock, "constant-learning").await;
    seed_release_target(&db, project).await;
    let approvals = PgReleaseApproval::new(db.app.clone(), clock.clone());
    let observations = PgReleaseObservations::new(db.app.clone(), clock.clone());
    World {
        db,
        clock,
        project,
        approvals,
        observations,
    }
}

impl World {
    /// Starts a run and drives it to its approval step, where it waits.
    pub async fn prepare(&self, key: &str) -> RunId {
        let run = start_release_run(&self.db, &self.clock, self.project, key).await;
        advance_to_approval(&self.db, &self.clock, run).await;
        run
    }

    /// Qualifies the run's candidate with `digest`, approves it and claims the deploy.
    pub async fn deploy(&self, run: RunId, digest: &str, workflow_run: &str) -> Deployed {
        seed_qualified_candidate(
            &self.db.app,
            &self.db.admin,
            self.clock.clone(),
            self.project,
            run,
            digest,
        )
        .await;
        let subject = candidate_subject(&self.db.app, self.clock.clone(), self.project, run).await;
        approve_release(
            &self.db.app,
            &self.clock,
            self.project,
            run,
            subject.clone(),
        )
        .await
        .expect("approve the candidate");
        let approval = self.approval_of(run).await;
        // The guard refuses a claim unless it names the target's current base digest.
        let live: Option<String> = sqlx::query_scalar(
            "SELECT base_digest FROM olympus.release_target WHERE project_id = $1",
        )
        .bind(self.project.as_uuid())
        .fetch_one(&self.db.admin)
        .await
        .expect("the release target");
        let request = ClaimRequest {
            live_digest: live,
            ..claim_request(approval, &subject, workflow_run)
        };
        let claimed = self
            .approvals
            .claim(&deploy_caller(self.project), request)
            .await
            .expect("claim the deploy");
        Deployed {
            operation_key: claimed.operation_key,
            digest: digest.into(),
            workflow_run: workflow_run.into(),
        }
    }

    /// Sends a report of the deployment.
    pub async fn send(&self, report: ReportRequest) -> Result<ReportOutcome, GuardError> {
        self.approvals
            .report(&deploy_caller(self.project), report)
            .await
    }

    /// A healthy report of the deployment, rolled out at `rolled_out`.
    pub async fn report(&self, deployed: &Deployed, rolled_out: DateTime<Utc>) -> ReportOutcome {
        self.send(report_request(
            &deployed.operation_key,
            &deployed.workflow_run,
            &deployed.digest,
            rolled_out,
        ))
        .await
        .expect("report the deploy")
    }

    /// The approval id of a run.
    pub async fn approval_of(&self, run: RunId) -> Uuid {
        sqlx::query_scalar("SELECT approval_id FROM olympus.release_approval WHERE run_id = $1")
            .bind(run.as_uuid())
            .fetch_one(&self.db.admin)
            .await
            .expect("one approval of the run")
    }

    /// The observation id of a run.
    pub async fn observation_of(&self, run: RunId) -> Uuid {
        sqlx::query_scalar("SELECT id FROM olympus.release_observation WHERE run_id = $1")
            .bind(run.as_uuid())
            .fetch_one(&self.db.admin)
            .await
            .expect("one observation of the run")
    }

    /// The newest observation view of a run.
    pub async fn view(&self, run: RunId) -> ObservationView {
        self.observations
            .run_observation(self.project, run)
            .await
            .expect("read the observation")
            .expect("the run exists")
            .expect("the run has an observation")
    }

    /// Counts the rows of a table.
    pub async fn count(&self, table: &str) -> i64 {
        sqlx::query_scalar(&format!("SELECT count(*) FROM olympus.{table}"))
            .fetch_one(&self.db.admin)
            .await
            .expect("count rows")
    }

    /// Counts the history events of a name for a run.
    pub async fn history(&self, run: RunId, name: &str) -> i64 {
        sqlx::query_scalar(
            "SELECT count(*) FROM olympus.execution_history WHERE run_id = $1 AND event_name = $2",
        )
        .bind(run.as_uuid())
        .bind(name)
        .fetch_one(&self.db.admin)
        .await
        .expect("count history")
    }

    /// Sets the clock to `at`.
    pub fn at(&self, at: DateTime<Utc>) {
        self.clock.set(at);
    }
}

/// A raw sample of the target, observed at `at` seconds after the window start.
pub fn sample(
    kind: SampleKind,
    at: DateTime<Utc>,
    value: f64,
    series: &str,
    image_digest: Option<&str>,
) -> RawSample {
    RawSample {
        kind,
        observed_at: at,
        value,
        namespace: NAMESPACE.into(),
        deployment: DEPLOYMENT.into(),
        series: series.into(),
        image_digest: image_digest.map(str::to_owned),
    }
}

/// Samples that meet every minimum and freshness limit when the window ends at `ends_at`.
pub fn complete_samples(ends_at: DateTime<Utc>, digest: &str) -> Vec<RawSample> {
    let mut samples = Vec::new();
    for seconds in [30, 60, 90] {
        let at = ends_at - Duration::seconds(seconds);
        samples.push(sample(SampleKind::Generation, at, 7.0, "", None));
        samples.push(sample(
            SampleKind::Restarts,
            at,
            0.0,
            POD_SERIES,
            Some(digest),
        ));
    }
    for k in 1..=10 {
        let at = ends_at - Duration::seconds(k * 10);
        samples.push(sample(SampleKind::ErrorRatio, at, 0.0, "", None));
    }
    samples
}

/// The window end of a deployment rolled out at `rolled_out`.
pub fn ends_at(rolled_out: DateTime<Utc>) -> DateTime<Utc> {
    rolled_out + Duration::seconds(WINDOW_SECS)
}

/// The instant `seconds` after `at`.
pub fn after(at: DateTime<Utc>, seconds: i64) -> DateTime<Utc> {
    at + Duration::seconds(seconds)
}

/// Ingests a restart counter that reached 2 on the deployed digest, then moves the clock to
/// 200 seconds into the window, before its end.
pub async fn restart_finding_signal(world: &World, run: RunId, start: DateTime<Utc>) {
    let id = world.observation_of(run).await;
    let good = digest();
    world
        .observations
        .ingest(
            id,
            vec![
                sample(
                    SampleKind::Restarts,
                    after(start, 60),
                    0.0,
                    POD_SERIES,
                    Some(good.as_str()),
                ),
                sample(
                    SampleKind::Restarts,
                    after(start, 120),
                    2.0,
                    POD_SERIES,
                    Some(good.as_str()),
                ),
            ],
        )
        .await
        .expect("ingest the restart counter");
    world.at(after(start, 200));
}

/// The pod and container of the restart samples.
pub const POD_SERIES: &str = "constant-learning-7d9f-abc/app";
