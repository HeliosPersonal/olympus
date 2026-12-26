//! Running a failed step of a run again as the next iteration of its node.

use super::{
    PgTaskBoard,
    recovery::{Restart, latest_steps, next_iteration},
    shared::{live_run, lock_task, other},
};
use crate::storage::history::{self, NewHistory};
use olympus_app::tasks::{RerunOutcome, TaskError};
use olympus_domain::{
    domain::{
        actor::Actor,
        status::{RunStatus, StepStatus},
    },
    ids::{ProjectId, RunId, TaskId},
    tasks::{TaskLifecycle, rerun_allowed},
};

impl PgTaskBoard {
    pub(crate) async fn rerun_step(
        &self,
        project: ProjectId,
        run: RunId,
        node_key: &str,
        actor: &Actor,
        channel: Option<&str>,
    ) -> Result<RerunOutcome, TaskError> {
        let mut tx = self.pool.begin().await.map_err(other)?;
        let task: uuid::Uuid =
            sqlx::query_scalar("SELECT task_id FROM olympus.run WHERE id=$1 AND project_id=$2")
                .bind(run.as_uuid())
                .bind(project.as_uuid())
                .fetch_optional(&mut *tx)
                .await
                .map_err(other)?
                .ok_or(TaskError::RunNotFound)?;
        let task = TaskId::from_uuid(task);
        let lifecycle = lock_task(&mut tx, project, task).await?.lifecycle;
        let (status, reason): (String, Option<String>) = sqlx::query_as(
            "SELECT status::text,status_reason FROM olympus.run WHERE id=$1 FOR UPDATE",
        )
        .bind(run.as_uuid())
        .fetch_one(&mut *tx)
        .await
        .map_err(other)?;
        if lifecycle == TaskLifecycle::Cancelled {
            return Err(TaskError::TaskCancelled);
        }
        if let Some(run_id) = live_run(&mut tx, task).await.map_err(other)?
            && run_id != run
        {
            return Err(TaskError::RunActive { run_id });
        }
        let latest_run: uuid::Uuid = sqlx::query_scalar(
            "SELECT id FROM olympus.run WHERE task_id=$1 ORDER BY created_at DESC,id DESC LIMIT 1",
        )
        .bind(task.as_uuid())
        .fetch_one(&mut *tx)
        .await
        .map_err(other)?;
        if latest_run != run.as_uuid() {
            return Err(TaskError::NotRerunnable);
        }
        let mut latest = latest_steps(&mut tx, run).await?;
        let step = latest.get(node_key).ok_or(TaskError::NotRerunnable)?;
        let run_status: RunStatus = status.parse().map_err(other)?;
        if step.is_parked() || !rerun_allowed(run_status, reason.as_deref(), step.status) {
            return Err(TaskError::NotRerunnable);
        }
        let now = self.clock.now();
        let previous = step.id;
        let next = next_iteration(&mut tx, step, StepStatus::Ready, now).await?;
        let (id, iteration) = (next.id, next.iteration);
        latest.insert(node_key.to_owned(), next);
        let restart = Restart {
            project,
            run,
            actor,
            now,
            run_failed: run_status == RunStatus::Failed,
        };
        restart.restart_stranded(&mut tx, &mut latest).await?;
        sqlx::query("UPDATE olympus.run SET status='running',status_reason=NULL,finished_at=NULL,updated_at=$2 WHERE id=$1")
            .bind(run.as_uuid())
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(other)?;
        let mut payload = serde_json::json!({"schema_version":1,"node_key":node_key,"iteration":iteration,"previous_step_id":previous});
        if let Some(channel) = channel {
            payload["channel"] = channel.into();
        }
        let event = NewHistory {
            project_id: project,
            run_id: run,
            step_id: Some(id),
            attempt_id: None,
            event_name: "workflow.run.rerun_started",
            from_status: Some(status),
            to_status: Some("running".into()),
            cause: Some("rerun".into()),
            actor: actor.clone(),
            payload,
            occurred_at: now,
        };
        history::append(&mut tx, &event).await.map_err(other)?;
        tx.commit().await.map_err(other)?;
        Ok(RerunOutcome {
            run_id: run,
            step_id: id,
            iteration,
        })
    }
}
