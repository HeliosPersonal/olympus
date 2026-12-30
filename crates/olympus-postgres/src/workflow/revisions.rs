use super::graph::WorkflowGraph;
use crate::{
    clock::Clock,
    domain::actor::Actor,
    ids::{ProjectId, WorkflowRevisionId, new_id},
};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_app::workflow::revisions::{
    PublishedWorkflow, WorkflowError, WorkflowRevisions, unapproved_deploys,
};
use olympus_domain::clock::SharedClock;
use sqlx::{PgConnection, PgPool, Row};

#[derive(Debug, Clone)]
pub struct WorkflowRevisionRow {
    pub id: WorkflowRevisionId,
    pub project_id: ProjectId,
    pub workflow_key: String,
    pub revision: i32,
    pub schema_version: i32,
    pub graph: WorkflowGraph,
    pub graph_sha256: [u8; 32],
    pub published_by: String,
    pub published_at: DateTime<Utc>,
}
#[derive(Debug, thiserror::Error)]
pub enum RevisionError {
    #[error("project not found")]
    ProjectNotFound,
    #[error("invalid graph: {0:?}")]
    InvalidGraph(Vec<String>),
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),
}
pub async fn publish_revision(
    pool: &PgPool,
    clock: &dyn Clock,
    project: ProjectId,
    workflow_key: &str,
    graph: &WorkflowGraph,
    actor: &Actor,
) -> Result<WorkflowRevisionRow, RevisionError> {
    super::validate::validate(graph).map_err(|errors| {
        RevisionError::InvalidGraph(errors.into_iter().map(|error| error.to_string()).collect())
    })?;
    let mut tx = pool.begin().await?;
    lock_publish(&mut tx, project, workflow_key).await?;
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM olympus.project WHERE id=$1)")
            .bind(project.0)
            .fetch_one(&mut *tx)
            .await?;
    if !exists {
        return Err(RevisionError::ProjectNotFound);
    }
    let row = insert_revision(&mut tx, clock.now(), project, workflow_key, graph, actor).await?;
    tx.commit().await?;
    Ok(row)
}

/// Makes the publishes of one workflow key run one after another, until the transaction ends.
pub(crate) async fn lock_publish(
    conn: &mut PgConnection,
    project: ProjectId,
    workflow_key: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(format!("workflow.publish:{project}:{workflow_key}"))
        .execute(conn)
        .await?;
    Ok(())
}

/// Adds the next revision of the key and its audit event. The caller has checked the graph
/// and holds [`lock_publish`].
pub(crate) async fn insert_revision(
    conn: &mut PgConnection,
    published_at: DateTime<Utc>,
    project: ProjectId,
    workflow_key: &str,
    graph: &WorkflowGraph,
    actor: &Actor,
) -> Result<WorkflowRevisionRow, sqlx::Error> {
    let revision: i32 = sqlx::query_scalar("SELECT COALESCE(max(revision),0)+1 FROM olympus.workflow_revision WHERE project_id=$1 AND workflow_key=$2").bind(project.0).bind(workflow_key).fetch_one(&mut *conn).await?;
    let row = WorkflowRevisionRow {
        id: WorkflowRevisionId(new_id()),
        project_id: project,
        workflow_key: workflow_key.into(),
        revision,
        schema_version: i32::from(graph.schema_version),
        graph: graph.clone(),
        graph_sha256: graph.sha256(),
        published_by: actor.as_history_string(),
        published_at,
    };
    sqlx::query("INSERT INTO olympus.workflow_revision (id,project_id,workflow_key,revision,schema_version,graph,graph_sha256,published_by,published_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)")
        .bind(row.id.0).bind(project.0).bind(workflow_key).bind(revision).bind(row.schema_version).bind(sqlx::types::Json(graph)).bind(row.graph_sha256.as_slice()).bind(&row.published_by).bind(row.published_at).execute(&mut *conn).await?;
    sqlx::query("INSERT INTO olympus.audit_event (id,project_id,actor,event_name,schema_version,payload,occurred_at) VALUES ($1,$2,$3,'workflow.revision.published',1,$4,$5)")
        .bind(new_id()).bind(project.0).bind(&row.published_by).bind(serde_json::json!({"workflow_key": workflow_key, "revision": revision, "workflow_revision_id": row.id})).bind(row.published_at).execute(conn).await?;
    Ok(row)
}

/// Implements [`WorkflowRevisions`] on one pool.
pub struct PgWorkflowRevisions {
    pool: PgPool,
    clock: SharedClock,
}

impl PgWorkflowRevisions {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }
}

fn adapter(error: impl std::error::Error + Send + Sync + 'static) -> WorkflowError {
    WorkflowError::Adapter(Box::new(error))
}

#[async_trait]
impl WorkflowRevisions for PgWorkflowRevisions {
    async fn latest(
        &self,
        project: ProjectId,
        workflow_key: &str,
    ) -> Result<Option<PublishedWorkflow>, WorkflowError> {
        let row = sqlx::query("SELECT revision, graph FROM olympus.workflow_revision WHERE project_id=$1 AND workflow_key=$2 ORDER BY revision DESC LIMIT 1")
            .bind(project.0)
            .bind(workflow_key)
            .fetch_optional(&self.pool)
            .await
            .map_err(adapter)?;
        row.map(|row| {
            let graph: sqlx::types::Json<WorkflowGraph> = row.try_get("graph").map_err(adapter)?;
            Ok(PublishedWorkflow {
                revision: row.try_get("revision").map_err(adapter)?,
                graph: graph.0,
            })
        })
        .transpose()
    }

    async fn publish(
        &self,
        project: ProjectId,
        workflow_key: &str,
        expected_revision: i32,
        graph: WorkflowGraph,
        actor: &Actor,
    ) -> Result<PublishedWorkflow, WorkflowError> {
        let mut problems: Vec<String> = match super::validate::validate(&graph) {
            Ok(()) => Vec::new(),
            Err(errors) => errors.iter().map(ToString::to_string).collect(),
        };
        problems.extend(unapproved_deploys(&graph));
        let mut tx = self.pool.begin().await.map_err(adapter)?;
        lock_publish(&mut tx, project, workflow_key)
            .await
            .map_err(adapter)?;
        let current: Option<i32> = sqlx::query_scalar("SELECT (SELECT max(revision) FROM olympus.workflow_revision WHERE project_id=p.id AND workflow_key=$2) FROM olympus.project p WHERE p.id=$1")
            .bind(project.0)
            .bind(workflow_key)
            .fetch_optional(&mut *tx)
            .await
            .map_err(adapter)?
            .ok_or(WorkflowError::ProjectNotFound)?;
        let current = current.unwrap_or(0);
        if !problems.is_empty() {
            return Err(WorkflowError::Invalid(problems));
        }
        if current != expected_revision {
            return Err(WorkflowError::Conflict { current });
        }
        let row = insert_revision(
            &mut tx,
            self.clock.now(),
            project,
            workflow_key,
            &graph,
            actor,
        )
        .await
        .map_err(adapter)?;
        tx.commit().await.map_err(adapter)?;
        Ok(PublishedWorkflow {
            revision: row.revision,
            graph: row.graph,
        })
    }
}
