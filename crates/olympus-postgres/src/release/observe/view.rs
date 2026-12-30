//! Reads of the open windows and of the observation of a run.

use olympus_app::{
    reads::ReadError,
    release::observe::{ObservationView, OpenObservation, SampleCounts},
};
use olympus_domain::ids::{ProjectId, RunId};
use serde_json::Value;

use super::{PgReleaseObservations, get, read_error};

const VIEW: &str = "SELECT o.id, o.status, o.status_reason, o.generation, o.image_digest, o.rollout_completed_at, o.window_start, o.ends_at, o.started_at, o.closed_at, i.finding_id, i.task_id, s.generation_times, s.restart_times, s.ratio_times, s.newest \
    FROM olympus.release_observation o \
    LEFT JOIN olympus.release_incident i ON i.observation_id = o.id \
    CROSS JOIN LATERAL (SELECT count(DISTINCT observed_at) FILTER (WHERE kind = 'generation') AS generation_times, \
        count(DISTINCT observed_at) FILTER (WHERE kind = 'restarts') AS restart_times, \
        count(DISTINCT observed_at) FILTER (WHERE kind = 'error_ratio') AS ratio_times, \
        max(observed_at) AS newest FROM olympus.release_signal_sample WHERE observation_id = o.id) s \
    WHERE o.project_id = $1 AND o.run_id = $2 ORDER BY o.started_at DESC, o.id DESC LIMIT 1";

const INCIDENTS: &str = "SELECT json_build_object('id', i.observation_id, 'created_at', i.created_at, 'target', t.target_id, 'namespace', t.namespace, 'deployment', t.deployment, \
        'severity', f.severity, 'summary', f.summary, 'signals', COALESCE(f.detail -> 'signals', '[]'), 'finding_id', i.finding_id, \
        'run_id', o.run_id, 'run_task_id', r.task_id, 'generation', o.generation, 'image_digest', o.image_digest, 'source_sha', o.source_sha, 'observation_status', o.status, \
        'task_id', i.task_id, 'task_key', k.task_key, 'task_title', k.title, 'suppressed_reason', i.suppressed_reason) \
    FROM olympus.release_incident i \
    JOIN olympus.release_observation o ON o.id = i.observation_id AND o.project_id = i.project_id \
    JOIN olympus.release_target t ON t.id = i.target_id AND t.project_id = i.project_id \
    JOIN olympus.finding f ON f.id = i.finding_id AND f.project_id = i.project_id \
    JOIN olympus.run r ON r.id = o.run_id AND r.project_id = i.project_id \
    LEFT JOIN olympus.task k ON k.id = i.task_id AND k.project_id = i.project_id \
    WHERE i.project_id = $1 ORDER BY i.created_at DESC, i.observation_id DESC LIMIT 200";

impl PgReleaseObservations {
    pub(super) async fn incidents_of(&self, project: ProjectId) -> Result<Vec<Value>, ReadError> {
        sqlx::query_scalar(INCIDENTS)
            .bind(project.as_uuid())
            .fetch_all(&self.pool)
            .await
            .map_err(read_error)
    }

    pub(super) async fn open_windows(&self) -> Result<Vec<OpenObservation>, ReadError> {
        let rows = sqlx::query("SELECT o.id, o.window_start, o.ends_at, t.namespace, t.deployment FROM olympus.release_observation o JOIN olympus.release_target t ON t.id = o.target_id WHERE o.status = 'observing' ORDER BY o.started_at, o.id")
            .fetch_all(&self.pool)
            .await
            .map_err(read_error)?;
        rows.iter()
            .map(|row| {
                Ok(OpenObservation {
                    id: get(row, "id")?,
                    namespace: get(row, "namespace")?,
                    deployment: get(row, "deployment")?,
                    window_start: get(row, "window_start")?,
                    ends_at: get(row, "ends_at")?,
                })
            })
            .collect()
    }

    pub(super) async fn newest_of_run(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<Option<ObservationView>>, ReadError> {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM olympus.run WHERE id = $1 AND project_id = $2)",
        )
        .bind(run.as_uuid())
        .bind(project.as_uuid())
        .fetch_one(&self.pool)
        .await
        .map_err(read_error)?;
        if !exists {
            return Ok(None);
        }
        let row = sqlx::query(VIEW)
            .bind(project.as_uuid())
            .bind(run.as_uuid())
            .fetch_optional(&self.pool)
            .await
            .map_err(read_error)?;
        let view = row
            .map(|row| {
                Ok::<_, ReadError>(ObservationView {
                    id: get(&row, "id")?,
                    status: get(&row, "status")?,
                    status_reason: get(&row, "status_reason")?,
                    generation: get(&row, "generation")?,
                    image_digest: get(&row, "image_digest")?,
                    rollout_completed_at: get(&row, "rollout_completed_at")?,
                    window_start: get(&row, "window_start")?,
                    ends_at: get(&row, "ends_at")?,
                    started_at: get(&row, "started_at")?,
                    closed_at: get(&row, "closed_at")?,
                    samples: SampleCounts {
                        generation: get(&row, "generation_times")?,
                        restarts: get(&row, "restart_times")?,
                        error_ratio: get(&row, "ratio_times")?,
                    },
                    newest_sample_at: get(&row, "newest")?,
                    finding_id: get(&row, "finding_id")?,
                    incident_task_id: get(&row, "task_id")?,
                })
            })
            .transpose()?;
        Ok(Some(view))
    }
}
