//! Queueing a task with a priority and a place in the manual order.

use olympus_app::tasks::{TaskError, TaskView};
use olympus_domain::{
    domain::actor::Actor,
    ids::{ProjectId, TaskId},
    tasks::{Brief, TaskLifecycle, is_queueable, place},
};

use super::{
    PgTaskBoard,
    intake_result::close_intake,
    read,
    shared::{LifecycleChange, audit_lifecycle, invalid, lock_project, lock_task, other},
};

impl PgTaskBoard {
    pub(super) async fn queue_task(
        &self,
        project: ProjectId,
        task: TaskId,
        priority: i16,
        before: Option<TaskId>,
        actor: &Actor,
    ) -> Result<TaskView, TaskError> {
        let mut tx = self.pool.begin().await.map_err(other)?;
        lock_project(&mut tx, project).await?;
        let locked = lock_task(&mut tx, project, task).await?;
        let from = locked.lifecycle;
        if from == TaskLifecycle::Cancelled {
            return Err(TaskError::TaskCancelled);
        }
        if !(1..=5).contains(&priority) {
            return Err(TaskError::Validation(vec![invalid("priority")]));
        }
        // A requeue changes no status and is not a transition.
        let changes = from != TaskLifecycle::Queued;
        if !is_queueable(from) {
            return Err(TaskError::InvalidState(from.as_db_str()));
        }
        let complete =
            serde_json::from_value::<Brief>(locked.brief).is_ok_and(|brief| brief.is_complete());
        if !complete {
            return Err(TaskError::BriefIncomplete);
        }
        let positioned: Vec<(uuid::Uuid, i64)> = sqlx::query_as("SELECT id,queue_position FROM olympus.task WHERE project_id=$1 AND queue_position IS NOT NULL ORDER BY queue_position")
            .bind(project.as_uuid())
            .fetch_all(&mut *tx)
            .await
            .map_err(other)?;
        let positioned: Vec<(TaskId, i64)> = positioned
            .into_iter()
            .map(|(id, position)| (TaskId::from_uuid(id), position))
            .collect();
        let placement = place(&positioned, task, before)
            .ok_or_else(|| TaskError::Validation(vec![invalid("before_task_id")]))?;
        for (other_task, position) in placement.renumbered {
            // A concurrent task cancel clears the position; it must stay cleared.
            sqlx::query("UPDATE olympus.task SET queue_position=$2 WHERE id=$1 AND queue_position IS NOT NULL")
                .bind(other_task.as_uuid())
                .bind(position)
                .execute(&mut *tx)
                .await
                .map_err(other)?;
        }
        let now = self.clock.now();
        sqlx::query("UPDATE olympus.task SET lifecycle='queued',priority=$2,queue_position=$3,updated_at=$4 WHERE id=$1")
            .bind(task.as_uuid())
            .bind(priority)
            .bind(placement.position)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(other)?;
        if from == TaskLifecycle::Draft {
            close_intake(&mut tx, task, now).await?;
        }
        let view = read::view(&mut tx, project, task).await?;
        if changes {
            let change = LifecycleChange {
                project,
                task,
                actor,
                at: now,
                from: Some(from),
                to: TaskLifecycle::Queued,
                cause: "queue",
            };
            audit_lifecycle(&mut tx, change).await?;
        }
        tx.commit().await.map_err(other)?;
        Ok(view)
    }
}
