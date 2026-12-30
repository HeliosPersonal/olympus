//! PostgreSQL adapter of the portal read models.

mod delivery;
mod events;
mod usage;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_app::{
    reads::{DeliveryEvidence, EventPage, PortalReads, ProjectScope, ReadError},
    run_graph::{RunHeader, RunSnapshot},
};
use olympus_domain::{
    ids::{ProjectId, RunId, StepId, TaskId},
    workflow::run_view::StepRecord,
};
use serde_json::Value;
use sqlx::{PgPool, Row, postgres::PgRow};

/// Implements [`PortalReads`] on one pool.
pub struct PgPortalReads {
    pool: PgPool,
}

impl PgPortalReads {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl PortalReads for PgPortalReads {
    async fn projects(&self, visible: ProjectScope) -> Result<Vec<Value>, ReadError> {
        let (all, ids) = match visible {
            ProjectScope::All => (true, Vec::new()),
            ProjectScope::Only(ids) => (false, ids),
        };
        sqlx::query_scalar(
            "SELECT json_build_object('id',p.id,'slug',p.slug,'name',p.name,'repository',r.repository) FROM project p LEFT JOIN project_repository r ON r.project_id=p.id WHERE ($1 OR p.id = ANY($2)) ORDER BY p.slug",
        )
        .bind(all)
        .bind(ids.iter().map(|id| id.as_uuid()).collect::<Vec<_>>())
        .fetch_all(&self.pool)
        .await
        .map_err(ReadError::new)
    }

    async fn project_exists(&self, project: ProjectId) -> Result<bool, ReadError> {
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM project WHERE id=$1)")
            .bind(project.as_uuid())
            .fetch_one(&self.pool)
            .await
            .map_err(ReadError::new)
    }

    async fn run(&self, project: ProjectId, run: RunId) -> Result<Option<Value>, ReadError> {
        sqlx::query_scalar("SELECT json_build_object('id',r.id,'project_id',r.project_id,'task_id',r.task_id,'task_revision',r.task_revision,'workflow_key',w.workflow_key,'workflow_revision',w.revision,'workflow_revision_id',r.workflow_revision_id,'source_revision',r.source_revision,'semantics_version',r.semantics_version,'status',r.status,'status_reason',r.status_reason,'created_at',r.created_at,'updated_at',r.updated_at) FROM run r JOIN workflow_revision w ON w.id=r.workflow_revision_id WHERE r.id=$1 AND r.project_id=$2")
            .bind(run.as_uuid())
            .bind(project.as_uuid())
            .fetch_optional(&self.pool)
            .await
            .map_err(ReadError::new)
    }

    async fn steps(&self, project: ProjectId, run: RunId) -> Result<Vec<Value>, ReadError> {
        sqlx::query_scalar("SELECT json_build_object('id',id,'node_key',node_key,'node_kind',node_kind,'iteration',iteration,'status',status,'status_reason',status_reason) FROM step WHERE run_id=$1 AND project_id=$2 ORDER BY created_at,id")
            .bind(run.as_uuid())
            .bind(project.as_uuid())
            .fetch_all(&self.pool)
            .await
            .map_err(ReadError::new)
    }

    async fn attempts(&self, project: ProjectId, run: RunId) -> Result<Vec<Value>, ReadError> {
        sqlx::query_scalar(
            "SELECT json_build_object('id',a.id,'step_id',a.step_id,'node_key',s.node_key,'attempt_no',a.attempt_no,'iteration',a.iteration,'status',a.status,'failure_class',a.failure_class,'worker_id',a.worker_id,'started_at',a.started_at,'finished_at',a.finished_at) FROM attempt a JOIN step s ON s.id=a.step_id AND s.project_id=a.project_id WHERE a.run_id=$1 AND a.project_id=$2 ORDER BY a.started_at, a.id",
        )
        .bind(run.as_uuid())
        .bind(project.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(ReadError::new)
    }

    async fn delivery_evidence(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<DeliveryEvidence>, ReadError> {
        delivery::read(&self.pool, project, run)
            .await
            .map_err(ReadError::new)
    }

    async fn usage(
        &self,
        project: ProjectId,
        since: Option<DateTime<Utc>>,
        limit: u32,
    ) -> Result<Vec<Value>, ReadError> {
        usage::read(&self.pool, project, since, limit)
            .await
            .map_err(ReadError::new)
    }

    async fn events(
        &self,
        project: ProjectId,
        before: Option<DateTime<Utc>>,
        limit: u32,
    ) -> Result<EventPage, ReadError> {
        events::read(&self.pool, project, before, limit)
            .await
            .map_err(ReadError::new)
    }

    async fn run_snapshot(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<RunSnapshot>, ReadError> {
        // One snapshot, so the run status and the step statuses belong to the same moment.
        let mut tx = self.pool.begin().await.map_err(ReadError::new)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx)
            .await
            .map_err(ReadError::new)?;
        let Some(row) = sqlx::query("SELECT r.id,r.task_id,r.status::text AS status,r.status_reason,w.workflow_key,w.revision,r.semantics_version,r.updated_at,w.graph FROM run r JOIN workflow_revision w ON w.id=r.workflow_revision_id WHERE r.id=$1 AND r.project_id=$2")
            .bind(run.as_uuid())
            .bind(project.as_uuid())
            .fetch_optional(&mut *tx)
            .await
            .map_err(ReadError::new)?
        else {
            return Ok(None);
        };
        let steps = sqlx::query("SELECT id,node_key,iteration,status::text AS status,attempt_count FROM step WHERE run_id=$1 AND project_id=$2 ORDER BY node_key,iteration")
            .bind(run.as_uuid())
            .bind(project.as_uuid())
            .fetch_all(&mut *tx)
            .await
            .map_err(ReadError::new)?;
        tx.commit().await.map_err(ReadError::new)?;
        let graph: Value = row.try_get("graph").map_err(ReadError::new)?;
        Ok(Some(RunSnapshot {
            run: run_header(&row).map_err(ReadError::new)?,
            graph: serde_json::from_value(graph).map_err(ReadError::new)?,
            steps: steps
                .iter()
                .map(step_record)
                .collect::<Result<_, _>>()
                .map_err(ReadError::new)?,
        }))
    }
}

fn status<T>(row: &PgRow) -> Result<T, sqlx::Error>
where
    T: std::str::FromStr,
    T::Err: std::error::Error + Send + Sync + 'static,
{
    row.try_get::<String, _>("status")?
        .parse()
        .map_err(|error: T::Err| sqlx::Error::Decode(Box::new(error)))
}

fn run_header(row: &PgRow) -> Result<RunHeader, sqlx::Error> {
    Ok(RunHeader {
        id: RunId::from_uuid(row.try_get("id")?),
        task_id: TaskId::from_uuid(row.try_get("task_id")?),
        status: status(row)?,
        status_reason: row.try_get("status_reason")?,
        workflow_key: row.try_get("workflow_key")?,
        workflow_revision: row.try_get("revision")?,
        semantics_version: row.try_get("semantics_version")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn step_record(row: &PgRow) -> Result<StepRecord, sqlx::Error> {
    Ok(StepRecord {
        step_id: StepId::from_uuid(row.try_get("id")?),
        node_key: row.try_get("node_key")?,
        iteration: row.try_get("iteration")?,
        status: status(row)?,
        attempt_count: row.try_get("attempt_count")?,
    })
}
