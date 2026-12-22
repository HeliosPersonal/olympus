//! What a resumed run owes to steps that settled while it was held. A settlement on a run that
//! is not running records the step only, so the run is evaluated again when the hold ends.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use olympus_app::capacity::CapacityError;
use olympus_domain::{
    domain::actor::Actor,
    ids::{ProjectId, RunId, StepId},
    workflow::{graph::WorkflowGraph, settlement},
};
use sqlx::{PgConnection, Row};

use super::other;
use crate::{
    ids::new_id,
    storage::history::{self, NewHistory},
};

/// The run that was just returned to `running`.
pub(super) struct Resumed<'a> {
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub actor: &'a Actor,
    pub now: DateTime<Utc>,
}

impl Resumed<'_> {
    fn event(
        &self,
        step_id: Option<StepId>,
        event_name: &'static str,
        from: &str,
        to: &str,
    ) -> NewHistory {
        NewHistory {
            project_id: self.project_id,
            run_id: self.run_id,
            step_id,
            attempt_id: None,
            event_name,
            from_status: Some(from.into()),
            to_status: Some(to.into()),
            cause: None,
            actor: self.actor.clone(),
            payload: serde_json::json!({"schema_version":1}),
            occurred_at: self.now,
        }
    }
}

/// Fails or blocks the run for a failed or rejected step; otherwise makes the unblocked steps
/// ready and finishes a run whose steps all succeeded.
pub(super) async fn settle(
    conn: &mut PgConnection,
    run: &Resumed<'_>,
) -> Result<(), CapacityError> {
    let graph: serde_json::Value = sqlx::query_scalar("SELECT w.graph FROM olympus.run r JOIN olympus.workflow_revision w ON w.id=r.workflow_revision_id WHERE r.id=$1")
        .bind(run.run_id.as_uuid())
        .fetch_one(&mut *conn)
        .await
        .map_err(other)?;
    let graph: WorkflowGraph = serde_json::from_value(graph).map_err(other)?;
    let rows = sqlx::query("SELECT DISTINCT ON (node_key) id,node_key,status::text AS status FROM olympus.step WHERE run_id=$1 ORDER BY node_key,iteration DESC")
        .bind(run.run_id.as_uuid())
        .fetch_all(&mut *conn)
        .await
        .map_err(other)?;
    let mut latest = HashMap::new();
    for row in rows {
        latest.insert(
            row.try_get::<String, _>("node_key").map_err(other)?,
            (
                StepId::from_uuid(row.try_get("id").map_err(other)?),
                row.try_get::<String, _>("status").map_err(other)?,
            ),
        );
    }
    let step_in = |status: &str| {
        latest
            .values()
            .find(|(_, found)| found == status)
            .map(|(id, _)| *id)
    };
    if let Some(step) = step_in("failed") {
        return stop_run(conn, run, step, "failed", "step_failed").await;
    }
    if let Some(step) = step_in("rejected") {
        return stop_run(conn, run, step, "blocked", "step_rejected").await;
    }
    let mut ready: Vec<StepId> = latest
        .iter()
        .filter(|(_, (_, status))| status == "succeeded")
        .flat_map(|(node, _)| settlement::ready_nodes(&graph, node, &latest))
        .collect();
    ready.sort_by_key(|id| id.as_uuid());
    ready.dedup();
    for step in ready {
        sqlx::query("UPDATE olympus.step SET status='ready',available_at=$2,updated_at=$2 WHERE id=$1 AND status='pending'")
            .bind(step.as_uuid())
            .bind(run.now)
            .execute(&mut *conn)
            .await
            .map_err(other)?;
        let event = run.event(Some(step), "workflow.step.ready", "pending", "ready");
        history::append(conn, &event).await.map_err(other)?;
    }
    if settlement::all_succeeded(&latest) {
        sqlx::query(
            "UPDATE olympus.run SET status='succeeded',updated_at=$2,finished_at=$2 WHERE id=$1",
        )
        .bind(run.run_id.as_uuid())
        .bind(run.now)
        .execute(&mut *conn)
        .await
        .map_err(other)?;
        let event = run.event(None, "workflow.run.succeeded", "running", "succeeded");
        history::append(conn, &event).await.map_err(other)?;
    }
    Ok(())
}

async fn stop_run(
    conn: &mut PgConnection,
    run: &Resumed<'_>,
    step: StepId,
    status: &str,
    reason: &str,
) -> Result<(), CapacityError> {
    sqlx::query("UPDATE olympus.run SET status=$2::olympus.run_status,status_reason=$3,updated_at=$4,finished_at=CASE WHEN $2='failed' THEN $4 ELSE finished_at END WHERE id=$1")
        .bind(run.run_id.as_uuid())
        .bind(status)
        .bind(reason)
        .bind(run.now)
        .execute(&mut *conn)
        .await
        .map_err(other)?;
    sqlx::query("INSERT INTO olympus.finding (id,project_id,run_id,step_id,kind,severity,summary,created_at) VALUES ($1,$2,$3,$4,$5,'blocking',$5,$6)")
        .bind(new_id())
        .bind(run.project_id.as_uuid())
        .bind(run.run_id.as_uuid())
        .bind(step.as_uuid())
        .bind(reason)
        .bind(run.now)
        .execute(&mut *conn)
        .await
        .map_err(other)?;
    let event_name = if status == "failed" {
        "workflow.run.failed"
    } else {
        "workflow.run.blocked"
    };
    let event = run.event(Some(step), event_name, "running", status);
    history::append(conn, &event).await.map_err(other)?;
    Ok(())
}
