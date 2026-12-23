//! The steps of a run around a rerun: the latest iteration of each node, and the work that
//! would never restart by itself. `reevaluate::settle` is not used: it would fail the run again
//! on the failed steps that are still to be rerun.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use olympus_app::tasks::TaskError;
use olympus_domain::{
    domain::{actor::Actor, status::StepStatus},
    ids::{ProjectId, RunId, StepId},
    tasks::is_unblocked,
    workflow::{graph::WorkflowGraph, retry::is_park_reason},
};
use sqlx::{PgConnection, Row};

use super::shared::other;
use crate::{
    ids::new_id,
    storage::history::{self, NewHistory},
};

pub(super) struct LatestStep {
    pub id: StepId,
    pub iteration: i32,
    pub status: StepStatus,
    reason: Option<String>,
}

impl LatestStep {
    /// Waits for quota or a login; its timer or the next resume runs it again.
    pub fn is_parked(&self) -> bool {
        self.status == StepStatus::Blocked && is_park_reason(self.reason.as_deref())
    }
}

/// Locks the steps of the run by id and returns the latest iteration of each node.
pub(super) async fn latest_steps(
    conn: &mut PgConnection,
    run: RunId,
) -> Result<HashMap<String, LatestStep>, TaskError> {
    let rows = sqlx::query("SELECT id,node_key,iteration,status::text AS status,status_reason FROM olympus.step WHERE run_id=$1 ORDER BY id FOR UPDATE")
        .bind(run.as_uuid())
        .fetch_all(conn)
        .await
        .map_err(other)?;
    let mut latest: HashMap<String, LatestStep> = HashMap::new();
    for row in rows {
        let node: String = row.try_get("node_key").map_err(other)?;
        let status: String = row.try_get("status").map_err(other)?;
        let step = LatestStep {
            id: StepId::from_uuid(row.try_get("id").map_err(other)?),
            iteration: row.try_get("iteration").map_err(other)?,
            status: status.parse().map_err(other)?,
            reason: row.try_get("status_reason").map_err(other)?,
        };
        if latest
            .get(&node)
            .is_none_or(|known| known.iteration < step.iteration)
        {
            latest.insert(node, step);
        }
    }
    Ok(latest)
}

/// Inserts the next iteration of the node of `previous`, cancelling its pending timers.
pub(super) async fn next_iteration(
    conn: &mut PgConnection,
    previous: &LatestStep,
    status: StepStatus,
    now: DateTime<Utc>,
) -> Result<LatestStep, TaskError> {
    let next = LatestStep {
        id: StepId::from_uuid(new_id()),
        iteration: previous.iteration + 1,
        status,
        reason: None,
    };
    sqlx::query("INSERT INTO olympus.step (id,project_id,run_id,node_key,node_kind,iteration,status,max_attempts,available_at,created_at,updated_at) SELECT $1,s.project_id,s.run_id,s.node_key,s.node_kind,$2,$3::olympus.step_status,(r.budget->>'max_attempts_per_step')::int,$4,$4,$4 FROM olympus.step s JOIN olympus.run r ON r.id=s.run_id WHERE s.id=$5")
        .bind(next.id.as_uuid())
        .bind(next.iteration)
        .bind(status.as_db_str())
        .bind(now)
        .bind(previous.id.as_uuid())
        .execute(&mut *conn)
        .await
        .map_err(other)?;
    cancel_timers(conn, previous.id).await?;
    Ok(next)
}

async fn cancel_timers(conn: &mut PgConnection, step: StepId) -> Result<(), TaskError> {
    sqlx::query("UPDATE olympus.timer SET state='cancelled' WHERE step_id=$1 AND state='pending'")
        .bind(step.as_uuid())
        .execute(conn)
        .await
        .map_err(other)?;
    Ok(())
}

pub(super) struct Restart<'a> {
    pub project: ProjectId,
    pub run: RunId,
    pub actor: &'a Actor,
    pub now: DateTime<Utc>,
    /// Parked steps of a failed run have nothing left to resume them.
    pub run_failed: bool,
}

impl Restart<'_> {
    async fn make_ready(
        &self,
        conn: &mut PgConnection,
        step: &LatestStep,
    ) -> Result<(), TaskError> {
        sqlx::query("UPDATE olympus.step SET status='ready',status_reason=NULL,available_at=$2,finished_at=NULL,updated_at=$2 WHERE id=$1")
            .bind(step.id.as_uuid())
            .bind(self.now)
            .execute(&mut *conn)
            .await
            .map_err(other)?;
        let event = NewHistory {
            project_id: self.project,
            run_id: self.run,
            step_id: Some(step.id),
            attempt_id: None,
            event_name: "workflow.step.ready",
            from_status: Some(step.status.as_db_str().into()),
            to_status: Some("ready".into()),
            cause: Some("rerun".into()),
            actor: self.actor.clone(),
            payload: serde_json::json!({"schema_version":1}),
            occurred_at: self.now,
        };
        history::append(conn, &event).await.map_err(other)?;
        Ok(())
    }

    /// Readies the parked steps of a failed run, gives every cancelled node a new iteration
    /// and readies the pending steps that nothing blocks any more.
    pub async fn restart_stranded(
        &self,
        conn: &mut PgConnection,
        latest: &mut HashMap<String, LatestStep>,
    ) -> Result<(), TaskError> {
        for step in latest.values_mut() {
            if self.run_failed && step.is_parked() {
                cancel_timers(conn, step.id).await?;
                self.make_ready(conn, step).await?;
                step.status = StepStatus::Ready;
            } else if step.status == StepStatus::Cancelled {
                *step = next_iteration(conn, step, StepStatus::Pending, self.now).await?;
            }
        }
        let graph: sqlx::types::Json<WorkflowGraph> = sqlx::query_scalar("SELECT w.graph FROM olympus.run r JOIN olympus.workflow_revision w ON w.id=r.workflow_revision_id WHERE r.id=$1")
            .bind(self.run.as_uuid())
            .fetch_one(&mut *conn)
            .await
            .map_err(other)?;
        let statuses: HashMap<String, StepStatus> = latest
            .iter()
            .map(|(node, step)| (node.clone(), step.status))
            .collect();
        for (node, step) in latest.iter() {
            if step.status == StepStatus::Pending && is_unblocked(&graph.0, node, &statuses) {
                self.make_ready(conn, step).await?;
            }
        }
        Ok(())
    }
}
