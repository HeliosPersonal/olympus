//! constant-learning-poc T8, AC-08: the orchestrator's observation tick closes windows from fresh signals only.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Duration, TimeZone, Utc};
use olympus_app::release::{
    approval::{ReleaseApproval, ReportRequest},
    observe::{
        ObservationSource, RawSample, ReleaseObservations, SampleKind, SourceError, SourceQuery,
    },
};
use olympus_domain::{
    clock::Clock,
    ids::{ProjectId, RunId},
};
use olympus_orchestrator::observe::{TickReport, tick};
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

const NAMESPACE: &str = "apps-production";
const DEPLOYMENT: &str = "constant-learning";
const POD: &str = "constant-learning-7d9f-abc/app";

/// What the fake source answers.
enum Answer {
    Samples(Vec<RawSample>),
    Fail,
}

/// A source that records its queries and answers a fixed result.
struct FakeSource {
    answer: Answer,
    queries: Mutex<Vec<SourceQuery>>,
}

#[async_trait]
impl ObservationSource for FakeSource {
    async fn fetch(&self, query: &SourceQuery) -> Result<Vec<RawSample>, SourceError> {
        self.queries.lock().expect("lock").push(SourceQuery {
            namespace: query.namespace.clone(),
            deployment: query.deployment.clone(),
            since: query.since,
            until: query.until,
        });
        match &self.answer {
            Answer::Samples(samples) => Ok(samples.iter().map(clone_sample).collect()),
            Answer::Fail => Err(SourceError::Unavailable("connection refused".into())),
        }
    }
}

fn clone_sample(sample: &RawSample) -> RawSample {
    RawSample {
        kind: sample.kind,
        observed_at: sample.observed_at,
        value: sample.value,
        namespace: sample.namespace.clone(),
        deployment: sample.deployment.clone(),
        series: sample.series.clone(),
        image_digest: sample.image_digest.clone(),
    }
}

fn source(answer: Answer) -> FakeSource {
    FakeSource {
        answer,
        queries: Mutex::new(Vec::new()),
    }
}

fn raw(
    kind: SampleKind,
    at: DateTime<Utc>,
    value: f64,
    series: &str,
    digest: Option<&str>,
) -> RawSample {
    RawSample {
        kind,
        observed_at: at,
        value,
        namespace: NAMESPACE.into(),
        deployment: DEPLOYMENT.into(),
        series: series.into(),
        image_digest: digest.map(str::to_owned),
    }
}

/// Signals that meet every minimum and freshness limit at the end of the window.
fn complete(ends_at: DateTime<Utc>, generation: f64, digest: &str) -> Vec<RawSample> {
    let mut samples = Vec::new();
    for seconds in [30, 60, 90] {
        let at = ends_at - Duration::seconds(seconds);
        samples.push(raw(SampleKind::Generation, at, generation, "", None));
        samples.push(raw(SampleKind::Restarts, at, 0.0, POD, Some(digest)));
    }
    for k in 1..=10 {
        samples.push(raw(
            SampleKind::ErrorRatio,
            ends_at - Duration::seconds(k * 10),
            0.0,
            "",
            None,
        ));
    }
    samples
}

struct World {
    db: TestDb,
    clock: Arc<ManualClock>,
    project: ProjectId,
    observations: PgReleaseObservations,
}

async fn world() -> World {
    let db = TestDb::fresh().await;
    let clock = Arc::new(ManualClock::new(
        Utc.with_ymd_and_hms(2026, 12, 26, 12, 0, 0).unwrap(),
    ));
    let project = release_project(&db, &clock, "constant-learning").await;
    seed_release_target(&db, project).await;
    let observations = PgReleaseObservations::new(db.app.clone(), clock.clone());
    World {
        db,
        clock,
        project,
        observations,
    }
}

impl World {
    /// Runs one release to a confirmed deploy at the current time and returns its run.
    async fn deployed(&self, key: &str, digest: &str) -> RunId {
        let run = start_release_run(&self.db, &self.clock, self.project, key).await;
        advance_to_approval(&self.db, &self.clock, run).await;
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
        .expect("approve");
        let approval: Uuid = sqlx::query_scalar(
            "SELECT approval_id FROM olympus.release_approval WHERE run_id = $1",
        )
        .bind(run.as_uuid())
        .fetch_one(&self.db.admin)
        .await
        .expect("the approval");
        let port = PgReleaseApproval::new(self.db.app.clone(), self.clock.clone());
        let claimed = port
            .claim(
                &deploy_caller(self.project),
                claim_request(approval, &subject, "700"),
            )
            .await
            .expect("claim");
        let report: ReportRequest =
            report_request(&claimed.operation_key, "700", digest, self.clock.now());
        port.report(&deploy_caller(self.project), report)
            .await
            .expect("report");
        run
    }

    async fn status(&self, run: RunId) -> (String, Option<String>) {
        let view = self
            .observations
            .run_observation(self.project, run)
            .await
            .expect("read")
            .expect("run")
            .expect("observation");
        (view.status, view.status_reason)
    }

    async fn tick(&self, source: Option<&dyn ObservationSource>) -> TickReport {
        tick(&self.observations, source, self.clock.as_ref())
            .await
            .expect("tick")
    }
}

fn digest() -> String {
    release_digest('1')
}

#[tokio::test]
async fn current_signals_close_healthy() {
    let world = world().await;
    let run = world.deployed("TICK-1", &digest()).await;
    let start = world.clock.now();
    let ends = start + Duration::seconds(1800);
    let fake = source(Answer::Samples(complete(ends, 7.0, &digest())));

    // Before the end the window stays open.
    world.clock.set(start + Duration::seconds(900));
    let report = world.tick(Some(&fake)).await;
    assert_eq!((report.processed, report.closed), (1, 0));
    assert_eq!(world.status(run).await.0, "observing");

    world.clock.set(ends);
    let report = world.tick(Some(&fake)).await;
    assert_eq!((report.processed, report.closed), (1, 1));
    assert_eq!(world.status(run).await, ("healthy".into(), None));

    // The query covers the window from its start to the earlier of now and its end.
    let queries = fake.queries.lock().expect("lock").clone();
    let last = queries.last().expect("a query");
    assert_eq!(last.namespace, NAMESPACE);
    assert_eq!(last.deployment, DEPLOYMENT);
    assert_eq!(last.since, start);
    assert_eq!(last.until, ends);
}

#[tokio::test]
async fn second_tick_processes_nothing_closed() {
    let world = world().await;
    let _run = world.deployed("TICK-2", &digest()).await;
    let ends = world.clock.now() + Duration::seconds(1800);
    let fake = source(Answer::Samples(complete(ends, 7.0, &digest())));
    world.clock.set(ends);
    world.tick(Some(&fake)).await;

    let report = world.tick(Some(&fake)).await;
    assert_eq!((report.processed, report.closed), (0, 0));
}

#[tokio::test]
async fn failing_source_closes_unknown_source_unavailable() {
    let world = world().await;
    let run = world.deployed("TICK-3", &digest()).await;
    let ends = world.clock.now() + Duration::seconds(1800);
    let fake = source(Answer::Fail);
    world.clock.set(ends);

    let report = world.tick(Some(&fake)).await;
    assert_eq!((report.processed, report.closed), (1, 1));
    assert_eq!(
        world.status(run).await,
        ("unknown".into(), Some("source_unavailable".into()))
    );
}

#[tokio::test]
async fn missing_source_stays_unknown() {
    let world = world().await;
    let run = world.deployed("TICK-4", &digest()).await;
    world.clock.set(world.clock.now() + Duration::seconds(1800));

    let report = world.tick(None).await;
    assert_eq!(report.closed, 1);
    let (status, reason) = world.status(run).await;
    assert_eq!(status, "unknown");
    assert_eq!(reason.as_deref(), Some("source_unavailable"));
}

#[tokio::test]
async fn generation_change_during_observation_is_unknown() {
    let world = world().await;
    let run = world.deployed("TICK-5", &digest()).await;
    let ends = world.clock.now() + Duration::seconds(1800);
    // The Deployment moved to generation 8 while the window observed generation 7.
    let fake = source(Answer::Samples(complete(ends, 8.0, &digest())));
    world.clock.set(ends - Duration::seconds(300));
    world.tick(Some(&fake)).await;

    assert_eq!(
        world.status(run).await,
        ("unknown".into(), Some("generation_changed".into()))
    );
}
