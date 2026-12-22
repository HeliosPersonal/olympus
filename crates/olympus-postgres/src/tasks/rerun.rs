//! Running a failed step of a run again as the next iteration of its node.

use olympus_app::tasks::{RerunOutcome, TaskError};
use olympus_domain::{
    domain::{
        actor::Actor,
        status::{RunStatus, StepStatus},
    },
    ids::{ProjectId, RunId, StepId, TaskId},
    tasks::{TaskLifecycle, rerun_allowed},
};
use sqlx::Row;

use super::{
    PgTaskBoard,
    shared::{live_run, lock_task, other},
};
use crate::{
    ids::new_id,
    storage::history::{self, NewHistory},
};

impl PgTaskBoard {
    pub(super) async fn rerun_step(
        &self,
        project: ProjectId,
        run: RunId,
        node_key: &str,
        actor: &Actor,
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
        let step = sqlx::query("SELECT id,iteration,status::text AS status FROM olympus.step WHERE run_id=$1 AND node_key=$2 ORDER BY iteration DESC LIMIT 1 FOR UPDATE")
            .bind(run.as_uuid())
            .bind(node_key)
            .fetch_optional(&mut *tx)
            .await
            .map_err(other)?
            .ok_or(TaskError::NotRerunnable)?;
        let run_status: RunStatus = status.parse().map_err(other)?;
        let step_status: String = step.try_get("status").map_err(other)?;
        let step_status: StepStatus = step_status.parse().map_err(other)?;
        if !rerun_allowed(run_status, reason.as_deref(), step_status) {
            return Err(TaskError::NotRerunnable);
        }
        let previous = StepId::from_uuid(step.try_get("id").map_err(other)?);
        let iteration = step.try_get::<i32, _>("iteration").map_err(other)? + 1;
        let id = StepId::from_uuid(new_id());
        let now = self.clock.now();
        sqlx::query("INSERT INTO olympus.step (id,project_id,run_id,node_key,node_kind,iteration,status,max_attempts,available_at,created_at,updated_at) SELECT $1,project_id,run_id,node_key,node_kind,$2,'ready',max_attempts,$3,$3,$3 FROM olympus.step WHERE id=$4")
            .bind(id.as_uuid())
            .bind(iteration)
            .bind(now)
            .bind(previous.as_uuid())
            .execute(&mut *tx)
            .await
            .map_err(other)?;
        sqlx::query(
            "UPDATE olympus.timer SET state='cancelled' WHERE step_id=$1 AND state='pending'",
        )
        .bind(previous.as_uuid())
        .execute(&mut *tx)
        .await
        .map_err(other)?;
        sqlx::query("UPDATE olympus.run SET status='running',status_reason=NULL,finished_at=NULL,updated_at=$2 WHERE id=$1")
            .bind(run.as_uuid())
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(other)?;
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
            payload: serde_json::json!({"schema_version":1,"node_key":node_key,"iteration":iteration,"previous_step_id":previous}),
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
