//! The reads and records behind the owner's commands.

use async_trait::async_trait;
use olympus_app::owner_channel::{ActivePause, AuditEntry, ControlError, OwnerStore};
use olympus_domain::{
    clock::SharedClock,
    domain::{actor::Actor, status::RunStatus, status::StepStatus},
    ids::{ProjectId, RunId, TaskId},
    owner_channel::{InboxLine, ParkedLine, RunChange, RunLine, SteeringEvent},
};
use serde_json::json;
use sqlx::{PgPool, Row, postgres::PgRow};

use crate::storage::audit::{self, NewAudit};

const RUN_LINE: &str = "SELECT r.id, r.project_id, t.task_key, r.status::text AS status, r.status_reason, s.node_key FROM olympus.run r JOIN olympus.task t ON t.id = r.task_id AND t.project_id = r.project_id LEFT JOIN LATERAL (SELECT st.node_key FROM olympus.step st WHERE st.run_id = r.id AND st.status IN ('claimed','waiting','ready','blocked') ORDER BY st.updated_at DESC, st.iteration DESC, st.id DESC LIMIT 1) s ON true";

/// Implements [`OwnerStore`] on one pool.
pub struct PgOwnerStore {
    pool: PgPool,
    clock: SharedClock,
}

impl PgOwnerStore {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }
}

fn other<E: std::error::Error + Send + Sync + 'static>(error: E) -> ControlError {
    ControlError::Other(Box::new(error))
}

fn run_line(row: &PgRow) -> Result<RunLine, ControlError> {
    let status: String = row.try_get("status").map_err(other)?;
    Ok(RunLine {
        run_id: RunId::from_uuid(row.try_get("id").map_err(other)?),
        project_id: ProjectId::from_uuid(row.try_get("project_id").map_err(other)?),
        task_key: row.try_get("task_key").map_err(other)?,
        status: status.parse().map_err(other)?,
        reason: row.try_get("status_reason").map_err(other)?,
        node_key: row.try_get("node_key").map_err(other)?,
    })
}

#[async_trait]
impl OwnerStore for PgOwnerStore {
    async fn inbox_lines(&self, limit: i64) -> Result<(i64, Vec<InboxLine>), ControlError> {
        let total = sqlx::query_scalar("SELECT count(*) FROM olympus.decision_inbox_item")
            .fetch_one(&self.pool)
            .await
            .map_err(other)?;
        let rows = sqlx::query("SELECT kind, task_key, since FROM olympus.decision_inbox_item ORDER BY since, item_id LIMIT $1")
            .bind(limit)
            .fetch_all(&self.pool)
            .await
            .map_err(other)?;
        let line = |row: &PgRow| -> Result<InboxLine, ControlError> {
            let kind: String = row.try_get("kind").map_err(other)?;
            Ok(InboxLine {
                kind: kind.parse().map_err(other)?,
                task_key: row.try_get("task_key").map_err(other)?,
                since: row.try_get("since").map_err(other)?,
            })
        };
        Ok((total, rows.iter().map(line).collect::<Result<_, _>>()?))
    }

    async fn find_task(&self, key: &str) -> Result<Option<(ProjectId, TaskId)>, ControlError> {
        let found: Option<(uuid::Uuid, uuid::Uuid)> = sqlx::query_as("SELECT project_id, id FROM olympus.task WHERE task_key = $1 ORDER BY updated_at DESC, id LIMIT 1")
            .bind(key)
            .fetch_optional(&self.pool)
            .await
            .map_err(other)?;
        Ok(found.map(|(project, task)| (ProjectId::from_uuid(project), TaskId(task))))
    }

    async fn task_run(
        &self,
        task: TaskId,
    ) -> Result<
        (
            Option<(RunStatus, Option<String>)>,
            Option<(String, StepStatus)>,
        ),
        ControlError,
    > {
        let run: Option<(uuid::Uuid, String, Option<String>)> = sqlx::query_as("SELECT id, status::text, status_reason FROM olympus.run WHERE task_id = $1 ORDER BY created_at DESC, id DESC LIMIT 1")
            .bind(task.0)
            .fetch_optional(&self.pool)
            .await
            .map_err(other)?;
        let Some((id, status, reason)) = run else {
            return Ok((None, None));
        };
        let step: Option<(String, String)> = sqlx::query_as("SELECT node_key, status::text FROM olympus.step WHERE run_id = $1 AND status IN ('claimed','waiting','ready','blocked') ORDER BY updated_at DESC, iteration DESC, id DESC LIMIT 1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(other)?;
        let step = step
            .map(|(node, status)| Ok::<_, ControlError>((node, status.parse().map_err(other)?)))
            .transpose()?;
        Ok((Some((status.parse().map_err(other)?, reason)), step))
    }

    async fn live_runs(&self, limit: i64) -> Result<Vec<RunLine>, ControlError> {
        let rows = sqlx::query(&format!("{RUN_LINE} WHERE r.status IN ('running','blocked','cancelling') ORDER BY r.updated_at DESC, r.id LIMIT $1"))
            .bind(limit)
            .fetch_all(&self.pool)
            .await
            .map_err(other)?;
        rows.iter().map(run_line).collect()
    }

    async fn run_line(&self, run: RunId) -> Result<Option<RunLine>, ControlError> {
        let row = sqlx::query(&format!("{RUN_LINE} WHERE r.id = $1"))
            .bind(run.as_uuid())
            .fetch_optional(&self.pool)
            .await
            .map_err(other)?;
        row.as_ref().map(run_line).transpose()
    }

    async fn parked(&self, limit: i64) -> Result<Vec<ParkedLine>, ControlError> {
        let rows = sqlx::query("SELECT t.task_key, (SELECT min(tm.due_at) FROM olympus.timer tm WHERE tm.run_id = r.id AND tm.kind = 'retry' AND tm.state = 'pending') AS resumes_at FROM olympus.run r JOIN olympus.task t ON t.id = r.task_id AND t.project_id = r.project_id WHERE r.status = 'blocked' AND r.status_reason = 'quota_exhausted' ORDER BY r.updated_at DESC, r.id LIMIT $1")
            .bind(limit)
            .fetch_all(&self.pool)
            .await
            .map_err(other)?;
        rows.iter()
            .map(|row| {
                Ok(ParkedLine {
                    task_key: row.try_get("task_key").map_err(other)?,
                    resumes_at: row.try_get("resumes_at").map_err(other)?,
                })
            })
            .collect()
    }

    async fn recent_runs(
        &self,
        limit: i64,
    ) -> Result<Vec<(ProjectId, RunId, String)>, ControlError> {
        let rows: Vec<(uuid::Uuid, uuid::Uuid, String)> = sqlx::query_as("SELECT r.project_id, r.id, t.task_key FROM olympus.run r JOIN olympus.task t ON t.id = r.task_id AND t.project_id = r.project_id WHERE r.created_at > $1 ORDER BY r.created_at DESC, r.id LIMIT $2")
            .bind(self.clock.now() - chrono::Duration::hours(24))
            .bind(limit)
            .fetch_all(&self.pool)
            .await
            .map_err(other)?;
        Ok(rows
            .into_iter()
            .map(|(project, run, key)| (ProjectId::from_uuid(project), RunId::from_uuid(run), key))
            .collect())
    }

    async fn active_pause(&self) -> Result<Option<ActivePause>, ControlError> {
        let found: Option<(i32, chrono::DateTime<chrono::Utc>)> = sqlx::query_as("SELECT previous_max_active, paused_at FROM olympus.owner_pause WHERE scope = 'agent_jobs' AND active")
            .fetch_optional(&self.pool)
            .await
            .map_err(other)?;
        Ok(found.map(|(previous_max_active, paused_at)| ActivePause {
            previous_max_active,
            paused_at,
        }))
    }

    async fn save_pause(&self, actor: &Actor, previous: i32) -> Result<(), ControlError> {
        sqlx::query("INSERT INTO olympus.owner_pause (scope, previous_max_active, active, paused_at, paused_by, resumed_at) VALUES ('agent_jobs', $1, true, $2, $3, NULL) ON CONFLICT (scope) DO UPDATE SET previous_max_active = excluded.previous_max_active, active = true, paused_at = excluded.paused_at, paused_by = excluded.paused_by, resumed_at = NULL")
            .bind(previous)
            .bind(self.clock.now())
            .bind(actor.as_history_string())
            .execute(&self.pool)
            .await
            .map_err(other)?;
        Ok(())
    }

    async fn end_pause(&self) -> Result<(), ControlError> {
        sqlx::query("UPDATE olympus.owner_pause SET active = false, resumed_at = $1 WHERE scope = 'agent_jobs' AND active")
            .bind(self.clock.now())
            .execute(&self.pool)
            .await
            .map_err(other)?;
        Ok(())
    }

    async fn audit(&self, entry: AuditEntry) -> Result<(), ControlError> {
        let (event_name, payload) = match entry.action {
            None => (
                "telegram.command.executed",
                json!({"schema_version":1,"channel":"telegram","update_id":entry.update_id,"command":entry.command,"target":entry.target,"outcome":entry.outcome}),
            ),
            Some(action) => (
                "telegram.action.applied",
                json!({"schema_version":1,"channel":"telegram","update_id":entry.update_id,"action":action.as_str(),"run_id":entry.run_id,"outcome":entry.outcome}),
            ),
        };
        let event = NewAudit {
            project_id: None,
            actor: Actor::Owner(entry.member),
            event_name,
            payload,
            occurred_at: self.clock.now(),
        };
        let mut conn = self.pool.acquire().await.map_err(other)?;
        audit::append(&mut conn, &event).await.map_err(other)?;
        Ok(())
    }

    async fn last_change(&self, run: RunId) -> Result<Option<RunChange>, ControlError> {
        let found: Option<(String, Option<String>, Option<String>, chrono::DateTime<chrono::Utc>)> = sqlx::query_as("SELECT actor, payload->>'channel', cause, occurred_at FROM olympus.execution_history WHERE run_id = $1 AND event_name IN ('workflow.run.paused', 'workflow.run.resumed', 'workflow.run.rerun_started', 'workflow.run.cancel_requested') ORDER BY seq DESC LIMIT 1")
            .bind(run.as_uuid())
            .fetch_optional(&self.pool)
            .await
            .map_err(other)?;
        Ok(found.map(|(actor, channel, cause, at)| RunChange {
            by_owner: actor.starts_with("owner:"),
            channel: channel.unwrap_or_else(|| {
                if cause.as_deref() == Some("Cancelled from Telegram") {
                    "telegram".to_owned()
                } else {
                    "portal".to_owned()
                }
            }),
            at,
        }))
    }

    async fn steering(&self, run: RunId, limit: i64) -> Result<Vec<SteeringEvent>, ControlError> {
        let rows: Vec<(chrono::DateTime<chrono::Utc>, String, i64)> = sqlx::query_as("SELECT occurred_at, action, update_id FROM (SELECT seq, occurred_at, payload->>'action' AS action, (payload->>'update_id')::bigint AS update_id FROM olympus.audit_event WHERE event_name = 'telegram.action.applied' AND payload->>'run_id' = $1 AND payload->>'outcome' = 'applied' AND payload->>'action' IN ('pause_run', 'resume_run', 'rerun_step', 'cancel_run') ORDER BY seq DESC LIMIT $2) newest ORDER BY seq")
            .bind(run.as_uuid().to_string())
            .bind(limit)
            .fetch_all(&self.pool)
            .await
            .map_err(other)?;
        Ok(rows
            .into_iter()
            .map(|(at, action, update_id)| SteeringEvent {
                at,
                action,
                update_id,
            })
            .collect())
    }
}
