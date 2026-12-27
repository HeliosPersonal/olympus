//! The owner's start of a queued task and the cancellation of its run.

use olympus_app::{
    runs::StartRunOutput,
    tasks::{RunCancel, StartTask, TaskError},
};
use olympus_domain::{
    domain::actor::Actor,
    ids::{ProjectId, RunId},
    tasks::{TaskLifecycle, can_transition_task},
    workflow::{cancel::CancelOutcome, semantics::SemanticsPolicy},
};
use sqlx::PgConnection;

use super::{
    PgTaskBoard,
    shared::{LifecycleChange, audit_lifecycle, lock_task, other, require_project},
};
use crate::workflow::{
    cancel::{self, CancelError},
    start_run::{self, LifecycleCheck, StartRunCommand, StartRunError},
};

async fn refusal(conn: &mut PgConnection, project: ProjectId, error: StartRunError) -> TaskError {
    match error {
        StartRunError::StaleTaskRevision { current } => TaskError::StaleRevision { current },
        StartRunError::TaskCancelled => TaskError::TaskCancelled,
        StartRunError::RunActive { run_id } => TaskError::RunActive { run_id },
        StartRunError::InvalidState(state) => TaskError::InvalidState(state),
        StartRunError::TaskNotFound => match require_project(conn, project).await {
            Ok(()) => TaskError::TaskNotFound,
            Err(error) => error,
        },
        StartRunError::Database(error) => other(error),
        error => TaskError::Start(error.into()),
    }
}

impl PgTaskBoard {
    /// One transaction: the run is inserted and the task becomes `started`, or nothing changes.
    pub(super) async fn start_task(&self, command: StartTask) -> Result<StartRunOutput, TaskError> {
        let StartTask {
            project,
            task,
            actor,
            ..
        } = command.clone();
        let run = StartRunCommand {
            project_id: project,
            request_key: command.request_key,
            task_id: task,
            expected_task_revision: command.expected_task_revision,
            workflow_key: "default".into(),
            expected_workflow_revision: None,
            source_revision: command.source_revision,
            role_policy: command.role_policy,
            budget: command.budget,
            route: command.route,
            actor: actor.clone(),
        };
        start_run::validate(&run).map_err(|error| TaskError::Start(error.into()))?;
        let mut tx = self.pool.begin().await.map_err(other)?;
        let version = SemanticsPolicy::release().current;
        let inserted = start_run::insert_run(
            &mut tx,
            self.clock.as_ref(),
            run,
            version,
            LifecycleCheck::Start,
            None,
            self.mirror.as_deref(),
        )
        .await;
        let out = match inserted {
            Ok(out) => out,
            Err(error) => return Err(refusal(&mut tx, project, error).await),
        };
        if out.replayed {
            return Ok(out);
        }
        // A task whose run was cancelled is already `started`.
        let from = lock_task(&mut tx, project, task).await?.lifecycle;
        if can_transition_task(from, TaskLifecycle::Started) {
            let now = self.clock.now();
            sqlx::query("UPDATE olympus.task SET lifecycle='started',updated_at=$2 WHERE id=$1")
                .bind(task.as_uuid())
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(other)?;
            let change = LifecycleChange {
                project,
                task,
                actor: &actor,
                at: now,
                from: Some(from),
                to: TaskLifecycle::Started,
                cause: "start",
            };
            audit_lifecycle(&mut tx, change).await?;
        }
        tx.commit().await.map_err(other)?;
        Ok(out)
    }

    pub(super) async fn cancel_task_run(
        &self,
        project: ProjectId,
        run: RunId,
        reason: &str,
        actor: &Actor,
    ) -> Result<RunCancel, TaskError> {
        let found: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM olympus.run WHERE id=$1 AND project_id=$2)",
        )
        .bind(run.as_uuid())
        .bind(project.as_uuid())
        .fetch_one(&self.pool)
        .await
        .map_err(other)?;
        if !found {
            return Err(TaskError::RunNotFound);
        }
        let outcome = cancel::cancel_run(&self.pool, self.clock.as_ref(), run, actor, reason)
            .await
            .map_err(|error| match error {
                CancelError::RunNotFound => TaskError::RunNotFound,
                CancelError::InvalidReason => TaskError::InvalidReason,
                CancelError::Database(error) => other(error),
            })?;
        match outcome {
            CancelOutcome::Requested { cancelling } => Ok(RunCancel::Requested { cancelling }),
            CancelOutcome::AlreadyRequested => Ok(RunCancel::AlreadyRequested),
            CancelOutcome::AlreadyTerminal => Err(TaskError::AlreadyTerminal),
        }
    }
}
