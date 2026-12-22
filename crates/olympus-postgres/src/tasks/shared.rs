//! Row locks, lookups and the lifecycle audit shared by the task operations.

use chrono::{DateTime, Utc};
use olympus_app::{runs::FieldError, tasks::TaskError};
use olympus_domain::{
    domain::actor::Actor,
    ids::{ProjectId, RunId, TaskId},
    tasks::TaskLifecycle,
};
use sqlx::{PgConnection, Row};

use crate::storage::audit::{self, NewAudit};

pub(super) fn other<E: std::error::Error + Send + Sync + 'static>(error: E) -> TaskError {
    TaskError::Other(Box::new(error))
}

pub(super) fn invalid(field: &str) -> FieldError {
    FieldError {
        field: field.into(),
        reason: "invalid value".into(),
    }
}

pub(super) struct LockedTask {
    pub lifecycle: TaskLifecycle,
    pub revision: i32,
    pub brief: serde_json::Value,
}

pub(super) async fn require_project(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<(), TaskError> {
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM olympus.project WHERE id=$1)")
            .bind(project.as_uuid())
            .fetch_one(conn)
            .await
            .map_err(other)?;
    exists.then_some(()).ok_or(TaskError::ProjectNotFound)
}

/// Serializes the writes that assign task keys and queue positions.
pub(super) async fn lock_project(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<(), TaskError> {
    sqlx::query("SELECT 1 FROM olympus.project WHERE id=$1 FOR NO KEY UPDATE")
        .bind(project.as_uuid())
        .fetch_optional(conn)
        .await
        .map_err(other)?
        .map(|_| ())
        .ok_or(TaskError::ProjectNotFound)
}

pub(super) async fn lock_task(
    conn: &mut PgConnection,
    project: ProjectId,
    task: TaskId,
) -> Result<LockedTask, TaskError> {
    let row = sqlx::query("SELECT lifecycle::text AS lifecycle,revision,brief FROM olympus.task WHERE id=$1 AND project_id=$2 FOR NO KEY UPDATE")
        .bind(task.as_uuid())
        .bind(project.as_uuid())
        .fetch_optional(&mut *conn)
        .await
        .map_err(other)?;
    let Some(row) = row else {
        require_project(conn, project).await?;
        return Err(TaskError::TaskNotFound);
    };
    let lifecycle: String = row.try_get("lifecycle").map_err(other)?;
    Ok(LockedTask {
        lifecycle: lifecycle.parse().map_err(other)?,
        revision: row.try_get("revision").map_err(other)?,
        brief: row.try_get("brief").map_err(other)?,
    })
}

/// The live run of a task. It stays the only one while the task row is locked.
pub(crate) async fn live_run(
    conn: &mut PgConnection,
    task: TaskId,
) -> Result<Option<RunId>, sqlx::Error> {
    let id: Option<uuid::Uuid> = sqlx::query_scalar(
        "SELECT id FROM olympus.run WHERE task_id=$1 AND status IN ('running','blocked','cancelling')",
    )
    .bind(task.as_uuid())
    .fetch_optional(conn)
    .await?;
    Ok(id.map(RunId::from_uuid))
}

pub(super) struct LifecycleChange<'a> {
    pub project: ProjectId,
    pub task: TaskId,
    pub actor: &'a Actor,
    pub at: DateTime<Utc>,
    pub from: Option<TaskLifecycle>,
    pub to: TaskLifecycle,
    pub cause: &'static str,
}

/// Must be the last statement of its transaction: the append takes a global lock until commit.
pub(super) async fn audit_lifecycle(
    conn: &mut PgConnection,
    change: LifecycleChange<'_>,
) -> Result<(), TaskError> {
    let event = NewAudit {
        project_id: Some(change.project),
        actor: change.actor.clone(),
        event_name: "task.lifecycle.changed",
        payload: serde_json::json!({
            "schema_version": 1,
            "task_id": change.task,
            "from": change.from,
            "to": change.to,
            "cause": change.cause,
        }),
        occurred_at: change.at,
    };
    audit::append(conn, &event).await.map_err(other)?;
    Ok(())
}
