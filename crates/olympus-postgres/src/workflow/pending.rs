//! The human steps that wait for a decision.

use chrono::{DateTime, Utc};
use sqlx::{PgPool, Row};

use super::{graph::WorkflowGraph, signals::SignalError};
use crate::ids::{ProjectId, RunId, StepId};

#[derive(Debug)]
pub struct PendingDecision {
    pub run_id: RunId,
    pub step_id: StepId,
    pub node_key: String,
    pub iteration: i32,
    pub waiting_since: DateTime<Utc>,
    pub approval_scope: Option<String>,
}

pub async fn pending_decisions(
    pool: &PgPool,
    project: ProjectId,
) -> Result<Vec<PendingDecision>, SignalError> {
    let rows = sqlx::query("SELECT s.run_id,s.id,s.node_key,s.iteration,s.wait_started_at,w.graph FROM olympus.step s JOIN olympus.run r ON r.id=s.run_id JOIN olympus.workflow_revision w ON w.id=r.workflow_revision_id WHERE s.project_id=$1 AND s.node_kind='human' AND s.status='waiting' ORDER BY s.wait_started_at,s.id").bind(project.as_uuid()).fetch_all(pool).await?;
    let mut out = Vec::new();
    for r in rows {
        let node_key: String = r.try_get("node_key")?;
        let graph: WorkflowGraph = serde_json::from_value(r.try_get("graph")?)
            .map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
        let approval_scope = graph
            .nodes
            .iter()
            .find(|n| n.key == node_key)
            .and_then(|n| n.config.get("approval_scope"))
            .and_then(|v| v.as_str())
            .map(str::to_owned);
        out.push(PendingDecision {
            run_id: RunId::from_uuid(r.try_get::<uuid::Uuid, _>("run_id")?),
            step_id: StepId::from_uuid(r.try_get::<uuid::Uuid, _>("id")?),
            node_key,
            iteration: r.try_get("iteration")?,
            waiting_since: r.try_get("wait_started_at")?,
            approval_scope,
        });
    }
    Ok(out)
}
