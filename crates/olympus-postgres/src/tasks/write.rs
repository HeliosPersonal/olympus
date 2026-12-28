//! Creating a draft and writing a task's later revisions.

use chrono::{DateTime, Utc};
use olympus_app::tasks::{TaskError, TaskScope, TaskView};
use olympus_domain::{
    domain::actor::Actor,
    ids::{ProjectId, TaskId},
    tasks::{Brief, Content, TaskLifecycle, invalid_brief_fields, is_valid_title},
};
use sqlx::PgConnection;

use super::{
    PgTaskBoard, read,
    shared::{LifecycleChange, audit_lifecycle, invalid, lock_project, lock_task, other},
};
use crate::ids::new_id;

async fn insert_revision(
    conn: &mut PgConnection,
    task: &TaskView,
    actor: &Actor,
    at: DateTime<Utc>,
) -> Result<(), TaskError> {
    sqlx::query("INSERT INTO olympus.task_revision (task_id,project_id,revision,title,brief,edited_by,edited_at) VALUES ($1,$2,$3,$4,$5,$6,$7)")
        .bind(task.id.as_uuid())
        .bind(task.project_id.as_uuid())
        .bind(task.revision)
        .bind(&task.title)
        .bind(&task.brief)
        .bind(actor.as_history_string())
        .bind(at)
        .execute(conn)
        .await
        .map_err(other)?;
    Ok(())
}

/// A task to create in the draft state.
pub(crate) struct Draft<'a> {
    /// Trimmed and valid.
    pub title: &'a str,
    pub brief: Brief,
    pub actor: &'a Actor,
    pub at: DateTime<Utc>,
}

/// Serializes the task keys of a project. Take it before any lock on a run or a step.
pub(crate) async fn lock_task_keys(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<(), TaskError> {
    lock_project(conn, project).await
}

/// Inserts a draft under the next task key. The caller holds the lock of the project and calls
/// `audit_draft` as the last statements of its transaction.
pub(crate) async fn insert_draft(
    conn: &mut PgConnection,
    project: ProjectId,
    draft: Draft<'_>,
) -> Result<TaskView, TaskError> {
    let number: String = sqlx::query_scalar("SELECT (COALESCE(max(substring(task_key FROM 3)::numeric),0)+1)::text FROM olympus.task WHERE project_id=$1 AND task_key ~ '^T-[0-9]+$'")
        .bind(project.as_uuid())
        .fetch_one(&mut *conn)
        .await
        .map_err(other)?;
    let id = TaskId::from_uuid(new_id());
    sqlx::query("INSERT INTO olympus.task (id,project_id,task_key,title,brief,created_at,updated_at) VALUES ($1,$2,$3,$4,$5,$6,$6)")
        .bind(id.as_uuid())
        .bind(project.as_uuid())
        .bind(format!("T-{number}"))
        .bind(draft.title)
        .bind(sqlx::types::Json(draft.brief))
        .bind(draft.at)
        .execute(&mut *conn)
        .await
        .map_err(other)?;
    let task = read::view(conn, project, id).await?;
    insert_revision(conn, &task, draft.actor, draft.at).await?;
    Ok(task)
}

pub(crate) async fn audit_draft(
    conn: &mut PgConnection,
    project: ProjectId,
    task: TaskId,
    actor: &Actor,
    at: DateTime<Utc>,
) -> Result<(), TaskError> {
    let change = LifecycleChange {
        project,
        task,
        actor,
        at,
        from: None,
        to: TaskLifecycle::Draft,
        cause: "create",
    };
    audit_lifecycle(conn, change).await
}

/// Writes `content` as the next revision of the task. The caller holds the lock of its row and
/// has validated the content.
pub(super) async fn revise(
    conn: &mut PgConnection,
    scope: TaskScope,
    content: &Content,
    actor: &Actor,
    at: DateTime<Utc>,
) -> Result<TaskView, TaskError> {
    sqlx::query(
        "UPDATE olympus.task SET revision=revision+1,title=$2,brief=$3,updated_at=$4 WHERE id=$1",
    )
    .bind(scope.task.as_uuid())
    .bind(&content.title)
    .bind(sqlx::types::Json(&content.brief))
    .bind(at)
    .execute(&mut *conn)
    .await
    .map_err(other)?;
    let view = read::view(conn, scope.project, scope.task).await?;
    insert_revision(conn, &view, actor, at).await?;
    Ok(view)
}

impl PgTaskBoard {
    pub(super) async fn create_task(
        &self,
        project: ProjectId,
        title: &str,
        actor: &Actor,
    ) -> Result<TaskView, TaskError> {
        if !is_valid_title(title) {
            return Err(TaskError::Validation(vec![invalid("title")]));
        }
        let mut tx = self.pool.begin().await.map_err(other)?;
        lock_project(&mut tx, project).await?;
        let now = self.clock.now();
        let draft = Draft {
            title: title.trim(),
            brief: Brief::default(),
            actor,
            at: now,
        };
        let task = insert_draft(&mut tx, project, draft).await?;
        audit_draft(&mut tx, project, task.id, actor, now).await?;
        tx.commit().await.map_err(other)?;
        Ok(task)
    }

    pub(super) async fn edit_task(
        &self,
        project: ProjectId,
        task: TaskId,
        expected_revision: i32,
        title: &str,
        brief: Brief,
        actor: &Actor,
    ) -> Result<TaskView, TaskError> {
        let mut tx = self.pool.begin().await.map_err(other)?;
        let locked = lock_task(&mut tx, project, task).await?;
        if locked.lifecycle == TaskLifecycle::Cancelled {
            return Err(TaskError::TaskCancelled);
        }
        let mut fields = invalid_brief_fields(&brief);
        if !is_valid_title(title) {
            fields.insert(0, "title");
        }
        if !fields.is_empty() {
            return Err(TaskError::Validation(
                fields.into_iter().map(invalid).collect(),
            ));
        }
        if locked.revision != expected_revision {
            return Err(TaskError::StaleRevision {
                current: locked.revision,
            });
        }
        let now = self.clock.now();
        let scope = TaskScope { project, task };
        let content = Content {
            title: title.trim().to_owned(),
            brief,
        };
        let view = revise(&mut tx, scope, &content, actor, now).await?;
        tx.commit().await.map_err(other)?;
        Ok(view)
    }
}
