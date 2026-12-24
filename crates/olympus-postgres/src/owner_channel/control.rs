//! The owner's pause and resume of one run. No signal row is written (ARCH-34).

use async_trait::async_trait;
use olympus_app::{
    owner_channel::{ControlError, RunControl},
    tasks::TaskError,
};
use olympus_domain::{
    clock::SharedClock,
    domain::{actor::Actor, status::RunStatus},
    ids::{ProjectId, RunId, StepId},
    owner_channel::{PauseOutcome, ResumeOutcome, RetryOutcome},
};
use serde_json::json;
use sqlx::{PgConnection, PgPool, Row};

use crate::{
    storage::history::{self, NewHistory},
    tasks::PgTaskBoard,
    workflow::reevaluate::{self, RunContext},
};

const PAUSED: &str = "paused_by_owner";

/// Implements [`RunControl`] on one pool.
pub struct PgRunControl {
    pool: PgPool,
    clock: SharedClock,
}

impl PgRunControl {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }
}

fn other<E: std::error::Error + Send + Sync + 'static>(error: E) -> ControlError {
    ControlError::Other(Box::new(error))
}

struct Locked {
    project: ProjectId,
    status: RunStatus,
    reason: Option<String>,
}

async fn lock(conn: &mut PgConnection, run: RunId) -> Result<Locked, ControlError> {
    let row = sqlx::query("SELECT project_id, status::text AS status, status_reason FROM olympus.run WHERE id = $1 FOR UPDATE")
        .bind(run.as_uuid())
        .fetch_optional(conn)
        .await
        .map_err(other)?
        .ok_or(ControlError::RunNotFound)?;
    let status: String = row.try_get("status").map_err(other)?;
    Ok(Locked {
        project: ProjectId::from_uuid(row.try_get("project_id").map_err(other)?),
        status: status.parse().map_err(other)?,
        reason: row.try_get("status_reason").map_err(other)?,
    })
}

async fn set_run(
    conn: &mut PgConnection,
    run: RunId,
    status: RunStatus,
    reason: Option<&str>,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<(), ControlError> {
    sqlx::query("UPDATE olympus.run SET status = $2::olympus.run_status, status_reason = $3, updated_at = $4 WHERE id = $1")
        .bind(run.as_uuid())
        .bind(status.as_db_str())
        .bind(reason)
        .bind(now)
        .execute(conn)
        .await
        .map_err(other)?;
    Ok(())
}

async fn ready_steps(conn: &mut PgConnection, run: RunId) -> Result<Vec<StepId>, ControlError> {
    let ids: Vec<uuid::Uuid> = sqlx::query_scalar(
        "SELECT id FROM olympus.step WHERE run_id = $1 AND status = 'ready' ORDER BY id",
    )
    .bind(run.as_uuid())
    .fetch_all(conn)
    .await
    .map_err(other)?;
    Ok(ids.into_iter().map(StepId::from_uuid).collect())
}

#[async_trait]
impl RunControl for PgRunControl {
    async fn pause_run(
        &self,
        actor: &Actor,
        run: RunId,
        channel: &str,
    ) -> Result<PauseOutcome, ControlError> {
        let now = self.clock.now();
        let mut tx = self.pool.begin().await.map_err(other)?;
        let found = lock(&mut tx, run).await?;
        if found.status == RunStatus::Blocked && found.reason.as_deref() == Some(PAUSED) {
            return Ok(PauseOutcome::AlreadyPaused);
        }
        if found.status != RunStatus::Running {
            return Ok(PauseOutcome::NotRunning(found.status));
        }
        set_run(&mut tx, run, RunStatus::Blocked, Some(PAUSED), now).await?;
        let event = NewHistory {
            project_id: found.project,
            run_id: run,
            step_id: None,
            attempt_id: None,
            event_name: "workflow.run.paused",
            from_status: Some("running".to_owned()),
            to_status: Some("blocked".to_owned()),
            cause: Some(PAUSED.to_owned()),
            actor: actor.clone(),
            payload: json!({"schema_version":1,"channel":channel}),
            occurred_at: now,
        };
        history::append(&mut tx, &event).await.map_err(other)?;
        tx.commit().await.map_err(other)?;
        Ok(PauseOutcome::Paused)
    }

    async fn resume_run(
        &self,
        actor: &Actor,
        project: Option<ProjectId>,
        run: RunId,
        channel: &str,
    ) -> Result<ResumeOutcome, ControlError> {
        let now = self.clock.now();
        let mut tx = self.pool.begin().await.map_err(other)?;
        let found = lock(&mut tx, run).await?;
        if project.is_some_and(|project| project != found.project) {
            return Err(ControlError::RunNotFound);
        }
        if found.status != RunStatus::Blocked || found.reason.as_deref() != Some(PAUSED) {
            return Ok(ResumeOutcome::NotPaused(found.status));
        }
        // An expired login outlasts a quota park.
        let held: Option<String> = sqlx::query_scalar("SELECT status_reason FROM olympus.step WHERE run_id = $1 AND status = 'blocked' AND status_reason IN ('auth_expired', 'quota_exhausted') ORDER BY (status_reason = 'auth_expired') DESC LIMIT 1")
            .bind(run.as_uuid())
            .fetch_optional(&mut *tx)
            .await
            .map_err(other)?;
        if let Some(reason) = held {
            set_run(&mut tx, run, RunStatus::Blocked, Some(&reason), now).await?;
            tx.commit().await.map_err(other)?;
            return Ok(ResumeOutcome::HeldAgain(reason));
        }
        let before = ready_steps(&mut tx, run).await?;
        set_run(&mut tx, run, RunStatus::Running, None, now).await?;
        let event = NewHistory {
            project_id: found.project,
            run_id: run,
            step_id: None,
            attempt_id: None,
            event_name: "workflow.run.resumed",
            from_status: Some("blocked".to_owned()),
            to_status: Some("running".to_owned()),
            cause: None,
            actor: actor.clone(),
            payload: json!({"schema_version":1,"channel":channel}),
            occurred_at: now,
        };
        history::append(&mut tx, &event).await.map_err(other)?;
        let context = RunContext {
            project_id: found.project,
            run_id: run,
            actor,
            now,
        };
        reevaluate::settle(&mut tx, &context).await.map_err(other)?;
        let after = lock(&mut tx, run).await?;
        let mut readied = ready_steps(&mut tx, run).await?;
        readied.retain(|step| !before.contains(step));
        tx.commit().await.map_err(other)?;
        Ok(match after.status {
            RunStatus::Blocked | RunStatus::Failed => {
                ResumeOutcome::HeldAgain(after.reason.unwrap_or_default())
            }
            _ => ResumeOutcome::Resumed { readied },
        })
    }

    async fn retry_run(
        &self,
        actor: &Actor,
        run: RunId,
        channel: &str,
    ) -> Result<RetryOutcome, ControlError> {
        let found: Option<(uuid::Uuid, Option<String>)> = sqlx::query_as(
            "SELECT project_id, node_key FROM olympus.decision_inbox_item WHERE item_id = $1",
        )
        .bind(format!("run:{}", run.as_uuid()))
        .fetch_optional(&self.pool)
        .await
        .map_err(other)?;
        let Some((project, Some(node))) = found else {
            return Ok(RetryOutcome::NotRetryable);
        };
        let board = PgTaskBoard::new(self.pool.clone(), self.clock.clone());
        let project = ProjectId::from_uuid(project);
        match board
            .rerun_step(project, run, &node, actor, Some(channel))
            .await
        {
            Ok(_) => Ok(RetryOutcome::Started),
            Err(
                TaskError::NotRerunnable | TaskError::RunActive { .. } | TaskError::TaskCancelled,
            ) => Ok(RetryOutcome::NotRetryable),
            Err(error) => Err(ControlError::Task(error)),
        }
    }
}
