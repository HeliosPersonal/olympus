//! The owner's cost limit of a task. A start reads it under the same row lock.

use olympus_app::tasks::{TaskError, TaskView};
use olympus_domain::{
    ids::{ProjectId, TaskId},
    tasks::TaskLifecycle,
};

use super::{
    PgTaskBoard, read,
    shared::{invalid, lock_task, other},
};

impl PgTaskBoard {
    /// The limit is not part of the brief, so the task keeps its revision.
    pub(super) async fn set_task_budget(
        &self,
        project: ProjectId,
        task: TaskId,
        budget_usd_micros: Option<i64>,
    ) -> Result<TaskView, TaskError> {
        let mut tx = self.pool.begin().await.map_err(other)?;
        if lock_task(&mut tx, project, task).await?.lifecycle == TaskLifecycle::Cancelled {
            return Err(TaskError::TaskCancelled);
        }
        if budget_usd_micros.is_some_and(|micros| micros <= 0) {
            return Err(TaskError::Validation(vec![invalid("budget_usd_micros")]));
        }
        sqlx::query("UPDATE olympus.task SET budget_usd_micros=$2,updated_at=$3 WHERE id=$1")
            .bind(task.as_uuid())
            .bind(budget_usd_micros)
            .bind(self.clock.now())
            .execute(&mut *tx)
            .await
            .map_err(other)?;
        let view = read::view(&mut tx, project, task).await?;
        tx.commit().await.map_err(other)?;
        Ok(view)
    }
}
