//! PostgreSQL adapter of the portal read models.

use async_trait::async_trait;
use olympus_app::reads::{PortalReads, ProjectScope, ReadError};
use olympus_domain::ids::{ProjectId, RunId, TaskId};
use serde_json::Value;
use sqlx::PgPool;

const TASK_VIEW: &str = "json_build_object('id',t.id,'project_id',t.project_id,'task_key',t.task_key,'revision',t.revision,'title',t.title,'brief',t.brief,'latest_run',(SELECT json_build_object('id',r.id,'status',r.status,'status_reason',r.status_reason,'workflow_revision',w.revision) FROM run r JOIN workflow_revision w ON w.id=r.workflow_revision_id WHERE r.task_id=t.id AND r.project_id=t.project_id ORDER BY r.created_at DESC, r.id DESC LIMIT 1))";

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
            "SELECT json_build_object('id',id,'slug',slug,'name',name) FROM project WHERE ($1 OR id = ANY($2)) ORDER BY slug",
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

    async fn tasks(&self, project: ProjectId) -> Result<Vec<Value>, ReadError> {
        let sql = format!(
            "SELECT {TASK_VIEW} FROM task t WHERE t.project_id=$1 ORDER BY t.task_key LIMIT 100"
        );
        sqlx::query_scalar(&sql)
            .bind(project.as_uuid())
            .fetch_all(&self.pool)
            .await
            .map_err(ReadError::new)
    }

    async fn task(&self, project: ProjectId, task: TaskId) -> Result<Option<Value>, ReadError> {
        let sql = format!("SELECT {TASK_VIEW} FROM task t WHERE t.id=$1 AND t.project_id=$2");
        sqlx::query_scalar(&sql)
            .bind(task.as_uuid())
            .bind(project.as_uuid())
            .fetch_optional(&self.pool)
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
}
