//! Cancelling a task that has no live run.

use olympus_app::tasks::{TaskError, TaskView};
use olympus_domain::{
    domain::actor::Actor,
    ids::{ProjectId, TaskId},
    tasks::{TaskLifecycle, can_transition_task},
};

use super::{
    PgTaskBoard,
    intake_result::close_intake,
    read,
    shared::{LifecycleChange, audit_lifecycle, live_run, lock_task, other},
};

impl PgTaskBoard {
    pub(super) async fn cancel_task(
        &self,
        project: ProjectId,
        task: TaskId,
        actor: &Actor,
    ) -> Result<TaskView, TaskError> {
        let mut tx = self.pool.begin().await.map_err(other)?;
        let from = lock_task(&mut tx, project, task).await?.lifecycle;
        if !can_transition_task(from, TaskLifecycle::Cancelled) {
            return Err(TaskError::TaskCancelled);
        }
        if let Some(run_id) = live_run(&mut tx, task).await.map_err(other)? {
            return Err(TaskError::RunActive { run_id });
        }
        let now = self.clock.now();
        sqlx::query("UPDATE olympus.task SET lifecycle='cancelled',queue_position=NULL,cancelled_at=$2,updated_at=$2 WHERE id=$1")
            .bind(task.as_uuid())
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(other)?;
        if from == TaskLifecycle::Draft {
            close_intake(&mut tx, task, now).await?;
        }
        let view = read::view(&mut tx, project, task).await?;
        let change = LifecycleChange {
            project,
            task,
            actor,
            at: now,
            from: Some(from),
            to: TaskLifecycle::Cancelled,
            cause: "cancel",
        };
        audit_lifecycle(&mut tx, change).await?;
        tx.commit().await.map_err(other)?;
        Ok(view)
    }
}
