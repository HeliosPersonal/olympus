//! PostgreSQL adapter of [`ReleaseObservations`].

mod incident;
mod rollback;
mod view;

use async_trait::async_trait;
use chrono::Duration;
use olympus_app::{
    reads::ReadError,
    release::{
        approval::ReportRequest,
        observe::{IngestReport, ObservationView, OpenObservation, RawSample, ReleaseObservations},
    },
};
use olympus_domain::{
    clock::{Clock, SharedClock},
    domain::actor::Actor,
    ids::{ProjectId, RunId, StepId},
    release::observe::{
        ObservationStatus, START_DEADLINE_SECS, Sample, SampleKind, UnknownReason, WINDOW_SECS,
        Window, classify,
    },
};
use serde_json::json;
use sqlx::{PgConnection, PgPool, Row, postgres::PgRow};
use uuid::Uuid;

use super::approval::read_error;
use crate::{
    ids::new_id,
    storage::history::{self, NewHistory},
    tasks::lock_task_keys,
};

/// Who the observation writes as.
const OBSERVER: &str = "olympus-observer";

/// Implements [`ReleaseObservations`] on one pool.
pub struct PgReleaseObservations {
    pool: PgPool,
    clock: SharedClock,
}

impl PgReleaseObservations {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }
}

fn observer() -> Actor {
    Actor::Machine(OBSERVER.to_owned())
}

fn get<'r, T>(row: &'r PgRow, column: &str) -> Result<T, ReadError>
where
    T: sqlx::Decode<'r, sqlx::Postgres> + sqlx::Type<sqlx::Postgres>,
{
    row.try_get(column).map_err(read_error)
}

async fn append_event(
    conn: &mut PgConnection,
    clock: &dyn Clock,
    (project, run, step): (ProjectId, RunId, StepId),
    event_name: &'static str,
    observation: Uuid,
) -> Result<(), ReadError> {
    let event = NewHistory {
        project_id: project,
        run_id: run,
        step_id: Some(step),
        attempt_id: None,
        event_name,
        from_status: None,
        to_status: None,
        cause: None,
        actor: observer(),
        payload: json!({"schema_version":1,"observation_id":observation}),
        occurred_at: clock.now(),
    };
    history::append(conn, &event).await.map_err(read_error)?;
    Ok(())
}

/// Opens the window of a confirmed rollout, in the report's transaction.
pub(super) async fn start_observation(
    conn: &mut PgConnection,
    clock: &dyn Clock,
    report: &ReportRequest,
    approval: &PgRow,
) -> Result<(), ReadError> {
    // A confirmed report always carries both.
    let (Some(digest), Some(rolled_out)) = (&report.observed_digest, report.rollout_completed_at)
    else {
        return Ok(());
    };
    let now = clock.now();
    let late = now - rolled_out > Duration::seconds(START_DEADLINE_SECS);
    let id = new_id();
    let inserted = sqlx::query("INSERT INTO olympus.release_observation (id, project_id, run_id, operation_id, target_id, candidate_id, source_sha, generation, image_digest, rollout_completed_at, window_start, ends_at, started_at, status_reason) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$10,$11,$12,$13) ON CONFLICT (project_id, operation_id) DO NOTHING")
        .bind(id)
        .bind(get::<Uuid>(approval, "project_id")?)
        .bind(get::<Uuid>(approval, "run_id")?)
        .bind(get::<Uuid>(approval, "operation_id")?)
        .bind(get::<Uuid>(approval, "target_row")?)
        .bind(get::<Option<Uuid>>(approval, "candidate_id")?)
        .bind(get::<String>(approval, "source_sha")?)
        .bind(report.observed_generation)
        .bind(digest)
        .bind(rolled_out)
        .bind(rolled_out + Duration::seconds(WINDOW_SECS))
        .bind(now)
        .bind(late.then(|| UnknownReason::LateStart.as_str()))
        .execute(&mut *conn)
        .await
        .map_err(read_error)?;
    if inserted.rows_affected() == 1 {
        let subject = (
            ProjectId::from_uuid(get(approval, "project_id")?),
            RunId(get(approval, "run_id")?),
            StepId::from_uuid(get(approval, "step_id")?),
        );
        append_event(conn, clock, subject, "release.observation.started", id).await?;
        supersede(conn, clock, approval, id).await?;
    }
    Ok(())
}

/// Closes the target's other open windows: the new rollout replaced the generation they watch.
async fn supersede(
    conn: &mut PgConnection,
    clock: &dyn Clock,
    approval: &PgRow,
    newest: Uuid,
) -> Result<(), ReadError> {
    let project: Uuid = get(approval, "project_id")?;
    let closed = sqlx::query("UPDATE olympus.release_observation o SET status = $4, status_reason = $5, closed_at = $6 FROM olympus.operation op WHERE op.id = o.operation_id AND o.project_id = $1 AND o.target_id = $2 AND o.id <> $3 AND o.status = 'observing' RETURNING o.id, o.run_id, op.step_id")
        .bind(project)
        .bind(get::<Uuid>(approval, "target_row")?)
        .bind(newest)
        .bind(ObservationStatus::Unknown.as_str())
        .bind(UnknownReason::GenerationChanged.as_str())
        .bind(clock.now())
        .fetch_all(&mut *conn)
        .await
        .map_err(read_error)?;
    for row in &closed {
        let subject = (
            ProjectId::from_uuid(project),
            RunId(get(row, "run_id")?),
            StepId::from_uuid(get(row, "step_id")?),
        );
        let id = get(row, "id")?;
        append_event(conn, clock, subject, "release.observation.unknown", id).await?;
    }
    Ok(())
}

fn status_of(text: &str) -> ObservationStatus {
    match text {
        "observing" => ObservationStatus::Observing,
        "healthy" => ObservationStatus::Healthy,
        "finding" => ObservationStatus::Finding,
        _ => ObservationStatus::Unknown,
    }
}

async fn samples(conn: &mut PgConnection, id: Uuid) -> Result<Vec<Sample>, ReadError> {
    let rows = sqlx::query("SELECT kind, observed_at, value FROM olympus.release_signal_sample WHERE observation_id = $1")
        .bind(id)
        .fetch_all(conn)
        .await
        .map_err(read_error)?;
    rows.iter()
        .map(|row| {
            let kind = match get::<String>(row, "kind")?.as_str() {
                "generation" => SampleKind::Generation,
                "restarts" => SampleKind::Restarts,
                _ => SampleKind::ErrorRatio,
            };
            Ok(Sample {
                kind,
                observed_at: get(row, "observed_at")?,
                value: get(row, "value")?,
            })
        })
        .collect()
}

impl PgReleaseObservations {
    async fn ingest_samples(
        &self,
        id: Uuid,
        samples: Vec<RawSample>,
    ) -> Result<IngestReport, ReadError> {
        let mut report = IngestReport::default();
        let mut tx = self.pool.begin().await.map_err(read_error)?;
        // The row lock keeps a close from running between the status check and the inserts.
        let Some(row) = sqlx::query("SELECT o.project_id, o.window_start, o.ends_at, o.image_digest, t.namespace, t.deployment FROM olympus.release_observation o JOIN olympus.release_target t ON t.id = o.target_id WHERE o.id = $1 AND o.status = 'observing' FOR UPDATE OF o")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(read_error)?
        else {
            return Ok(report);
        };
        let project: Uuid = get(&row, "project_id")?;
        let start: chrono::DateTime<chrono::Utc> = get(&row, "window_start")?;
        let end: chrono::DateTime<chrono::Utc> = get(&row, "ends_at")?;
        let digest: String = get(&row, "image_digest")?;
        let namespace: String = get(&row, "namespace")?;
        let deployment: String = get(&row, "deployment")?;
        for sample in samples {
            let correlated = sample.namespace == namespace
                && sample.deployment == deployment
                && (start..=end).contains(&sample.observed_at)
                && (sample.kind != SampleKind::Restarts
                    || sample.image_digest.as_deref() == Some(digest.as_str()));
            if !correlated {
                report.uncorrelated += 1;
                continue;
            }
            let inserted = sqlx::query("INSERT INTO olympus.release_signal_sample (id, project_id, observation_id, kind, observed_at, value, series) VALUES ($1,$2,$3,$4,$5,$6,$7) ON CONFLICT DO NOTHING")
                .bind(new_id())
                .bind(project)
                .bind(id)
                .bind(sample.kind.as_str())
                .bind(sample.observed_at)
                .bind(sample.value)
                .bind(&sample.series)
                .execute(&mut *tx)
                .await
                .map_err(read_error)?;
            if inserted.rows_affected() == 1 {
                report.stored += 1;
            } else {
                report.duplicates += 1;
            }
        }
        tx.commit().await.map_err(read_error)?;
        Ok(report)
    }

    async fn evaluate_window(
        &self,
        id: Uuid,
        source_failed: bool,
    ) -> Result<ObservationStatus, ReadError> {
        let mut tx = self.pool.begin().await.map_err(read_error)?;
        let project: Uuid =
            sqlx::query_scalar("SELECT project_id FROM olympus.release_observation WHERE id = $1")
                .bind(id)
                .fetch_one(&mut *tx)
                .await
                .map_err(read_error)?;
        let project = ProjectId::from_uuid(project);
        lock_task_keys(&mut tx, project).await.map_err(read_error)?;
        let row = sqlx::query("SELECT o.run_id, o.target_id, o.generation, o.image_digest, o.ends_at, o.status, o.status_reason, op.step_id, t.target_id AS target_name FROM olympus.release_observation o JOIN olympus.operation op ON op.id = o.operation_id JOIN olympus.release_target t ON t.id = o.target_id WHERE o.id = $1 FOR UPDATE OF o")
            .bind(id)
            .fetch_one(&mut *tx)
            .await
            .map_err(read_error)?;
        let current: String = get(&row, "status")?;
        if current != ObservationStatus::Observing.as_str() {
            return Ok(status_of(&current));
        }
        let reason: Option<String> = get(&row, "status_reason")?;
        let window = Window {
            generation: get(&row, "generation")?,
            ends_at: get(&row, "ends_at")?,
            late_start: reason.as_deref() == Some(UnknownReason::LateStart.as_str()),
            source_failed,
        };
        let now = self.clock.now();
        let result = classify(&window, &samples(&mut tx, id).await?, now);
        let event = match result.status {
            ObservationStatus::Observing => return Ok(result.status),
            ObservationStatus::Healthy => "release.observation.healthy",
            ObservationStatus::Finding => "release.observation.finding",
            ObservationStatus::Unknown => "release.observation.unknown",
        };
        sqlx::query("UPDATE olympus.release_observation SET status = $2, status_reason = $3, closed_at = $4 WHERE id = $1")
            .bind(id)
            .bind(result.status.as_str())
            .bind(result.reason.map(UnknownReason::as_str))
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(read_error)?;
        let run = RunId(get(&row, "run_id")?);
        let step = StepId::from_uuid(get(&row, "step_id")?);
        append_event(
            &mut tx,
            self.clock.as_ref(),
            (project, run, step),
            event,
            id,
        )
        .await?;
        if result.status == ObservationStatus::Finding {
            let regression = incident::Regression {
                observation: id,
                project,
                run,
                step,
                target: get(&row, "target_id")?,
                target_name: get(&row, "target_name")?,
                generation: window.generation,
                image_digest: get(&row, "image_digest")?,
                signals: result.signals,
            };
            incident::record(&mut tx, self.clock.as_ref(), &regression).await?;
        }
        tx.commit().await.map_err(read_error)?;
        Ok(result.status)
    }
}

#[async_trait]
impl ReleaseObservations for PgReleaseObservations {
    async fn incidents(&self, project: ProjectId) -> Result<Vec<serde_json::Value>, ReadError> {
        self.incidents_of(project).await
    }

    async fn open(&self) -> Result<Vec<OpenObservation>, ReadError> {
        self.open_windows().await
    }

    async fn ingest(&self, id: Uuid, samples: Vec<RawSample>) -> Result<IngestReport, ReadError> {
        self.ingest_samples(id, samples).await
    }

    async fn evaluate(
        &self,
        id: Uuid,
        source_failed: bool,
    ) -> Result<ObservationStatus, ReadError> {
        self.evaluate_window(id, source_failed).await
    }

    async fn run_observation(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<Option<ObservationView>>, ReadError> {
        self.newest_of_run(project, run).await
    }

    async fn prepare_rollbacks(&self) -> Result<u32, ReadError> {
        self.prepare_due().await
    }
}
