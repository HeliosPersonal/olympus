use olympus_domain::workflow::settlement::{self, RunAction};
use std::collections::HashMap;

pub use super::receipts::{CommitError, CommitOutcome, commit_result};
#[cfg(any(test, feature = "testing"))]
pub use super::receipts::{CommitFailpoint, commit_result_with_failpoint};
use super::{
    graph::{EdgeKind, WorkflowGraph},
    receipts::StepResult,
};

use crate::{
    clock::Clock,
    domain::{
        actor::Actor,
        status::{NodeKind, RunStatus, StepStatus},
    },
    ids::{AttemptId, ProjectId, RunId, StepId, new_id},
};
use chrono::{DateTime, Utc};
use sqlx::{PgConnection, Row};

#[derive(Debug, Clone)]
pub struct StepRow {
    pub id: StepId,
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub node_key: String,
    pub node_kind: NodeKind,
    pub iteration: i32,
    pub status: StepStatus,
    pub fencing_token: i64,
    pub attempt_count: i32,
    pub max_attempts: i32,
    pub available_at: DateTime<Utc>,
}
pub struct Settlement {
    pub result: StepResult,
    pub receipt_id: Option<uuid::Uuid>,
    pub attempt_id: Option<AttemptId>,
}
pub struct Unblocked {
    pub ready: Vec<StepId>,
    pub created: Vec<StepId>,
    pub run_status: RunStatus,
}

async fn graph(conn: &mut PgConnection, step: &StepRow) -> Result<WorkflowGraph, CommitError> {
    let value: serde_json::Value = sqlx::query_scalar("SELECT w.graph FROM olympus.run r JOIN olympus.workflow_revision w ON w.id=r.workflow_revision_id WHERE r.id=$1 AND r.project_id=$2")
        .bind(step.run_id.as_uuid()).bind(step.project_id.as_uuid()).fetch_one(conn).await?;
    serde_json::from_value(value)
        .map_err(|e| CommitError::Database(sqlx::Error::Decode(Box::new(e))))
}

pub async fn mapped_step_status(
    conn: &mut PgConnection,
    step: &StepRow,
    result: &StepResult,
) -> Result<StepStatus, CommitError> {
    let mut rework_iteration = None;
    if step.node_kind == NodeKind::Gate && matches!(result, StepResult::GateFailed { .. }) {
        let g = graph(&mut *conn, step).await?;
        if let Some(edge) = g
            .edges
            .iter()
            .find(|e| e.kind == EdgeKind::Rework && e.from == step.node_key)
        {
            let iteration: i32 = sqlx::query_scalar(
                "SELECT max(iteration) FROM olympus.step WHERE run_id=$1 AND node_key=$2",
            )
            .bind(step.run_id.as_uuid())
            .bind(&edge.to)
            .fetch_one(conn)
            .await?;
            rework_iteration = Some((iteration, edge.max_iterations.unwrap_or(0) as i32));
        }
    }
    Ok(settlement::mapped_step_status(
        step.node_kind,
        result,
        rework_iteration,
    )?)
}

async fn history(
    conn: &mut PgConnection,
    subject: (&StepRow, Option<AttemptId>),
    actor: &Actor,
    clock: &dyn Clock,
    event: &str,
    statuses: (Option<&str>, Option<&str>),
    payload: serde_json::Value,
) -> Result<(), CommitError> {
    let (step, attempt_id) = subject;
    sqlx::query("INSERT INTO olympus.execution_history (id,project_id,run_id,step_id,attempt_id,event_name,schema_version,from_status,to_status,actor,payload,occurred_at) VALUES ($1,$2,$3,$4,$5,$6,1,$7,$8,$9,$10,$11)")
        .bind(new_id()).bind(step.project_id.as_uuid()).bind(step.run_id.as_uuid()).bind(step.id.as_uuid()).bind(attempt_id.map(|id| id.as_uuid())).bind(event).bind(statuses.0).bind(statuses.1).bind(actor.as_history_string()).bind(payload).bind(clock.now()).execute(conn).await?;
    Ok(())
}

pub async fn settle_and_unblock(
    conn: &mut PgConnection,
    clock: &dyn Clock,
    actor: &Actor,
    step: &StepRow,
    settlement: Settlement,
) -> Result<Unblocked, CommitError> {
    let mapped = mapped_step_status(&mut *conn, step, &settlement.result).await?;
    let (event, name) = match mapped {
        StepStatus::Succeeded => ("workflow.step.succeeded", "succeeded"),
        StepStatus::Failed => ("workflow.step.failed", "failed"),
        StepStatus::Blocked => ("workflow.step.blocked", "blocked"),
        _ => ("workflow.step.rejected", "rejected"),
    };
    let from_status = match step.status {
        StepStatus::Pending => "pending",
        StepStatus::Ready => "ready",
        StepStatus::Claimed => "claimed",
        StepStatus::Blocked => "blocked",
        StepStatus::Waiting => "waiting",
        StepStatus::Succeeded => "succeeded",
        StepStatus::Failed => "failed",
        StepStatus::Rejected => "rejected",
        StepStatus::Cancelled => "cancelled",
    };
    history(
        &mut *conn,
        (step, settlement.attempt_id),
        actor,
        clock,
        event,
        (Some(from_status), Some(name)),
        serde_json::json!({"schema_version":1}),
    )
    .await?;
    let status: String = sqlx::query_scalar("SELECT status::text FROM olympus.run WHERE id=$1")
        .bind(step.run_id.as_uuid())
        .fetch_one(&mut *conn)
        .await?;
    let run_status = match status.as_str() {
        "running" => RunStatus::Running,
        "blocked" => RunStatus::Blocked,
        "cancelling" => RunStatus::Cancelling,
        "cancelled" => RunStatus::Cancelled,
        "succeeded" => RunStatus::Succeeded,
        _ => RunStatus::Failed,
    };
    let mut out = Unblocked {
        ready: vec![],
        created: vec![],
        run_status,
    };
    if run_status != RunStatus::Running {
        return Ok(out);
    }
    let g = graph(&mut *conn, step).await?;
    let mapped = mapped_step_status(&mut *conn, step, &settlement.result).await?;
    let action = settlement::run_action(
        run_status,
        mapped,
        &settlement.result,
        g.edges
            .iter()
            .any(|e| e.kind == EdgeKind::Rework && e.from == step.node_key),
    );
    if matches!(
        action,
        RunAction::Fail | RunAction::BlockLimit | RunAction::BlockRejected
    ) {
        let (run, reason, severity) = match action {
            RunAction::Fail => ("failed", "step_failed", "blocking"),
            RunAction::BlockLimit => ("blocked", "rework_limit_reached", "blocking"),
            _ => ("blocked", "step_rejected", "blocking"),
        };
        sqlx::query("UPDATE olympus.run SET status=$2::olympus.run_status,status_reason=$3,updated_at=$4,finished_at=CASE WHEN $2='failed' THEN $4 ELSE finished_at END WHERE id=$1").bind(step.run_id.as_uuid()).bind(run).bind(reason).bind(clock.now()).execute(&mut *conn).await?;
        sqlx::query("INSERT INTO olympus.finding (id,project_id,run_id,step_id,attempt_id,kind,severity,summary,created_at) VALUES ($1,$2,$3,$4,$5,$6,$7::olympus.finding_severity,$6,$8)").bind(new_id()).bind(step.project_id.as_uuid()).bind(step.run_id.as_uuid()).bind(step.id.as_uuid()).bind(settlement.attempt_id.map(|id| id.as_uuid())).bind(reason).bind(severity).bind(clock.now()).execute(&mut *conn).await?;
        history(
            &mut *conn,
            (step, None),
            actor,
            clock,
            if run == "failed" {
                "workflow.run.failed"
            } else {
                "workflow.run.blocked"
            },
            (Some("running"), Some(run)),
            serde_json::json!({"schema_version":1}),
        )
        .await?;
        out.run_status = if run == "failed" {
            RunStatus::Failed
        } else {
            RunStatus::Blocked
        };
        return Ok(out);
    }
    if matches!(&settlement.result, StepResult::GateFailed { .. }) {
        let edge = g
            .edges
            .iter()
            .find(|e| e.kind == EdgeKind::Rework && e.from == step.node_key)
            .expect("rework edge checked");
        let iteration: i32 = sqlx::query_scalar(
            "SELECT max(iteration)+1 FROM olympus.step WHERE run_id=$1 AND node_key=$2",
        )
        .bind(step.run_id.as_uuid())
        .bind(&edge.to)
        .fetch_one(&mut *conn)
        .await?;
        for node_key in settlement::rework_nodes(&g, &edge.from, &edge.to) {
            let id = StepId(new_id());
            let ready = node_key == edge.to;
            sqlx::query("INSERT INTO olympus.step (id,project_id,run_id,node_key,node_kind,iteration,status,max_attempts,available_at,created_at,updated_at) SELECT $1,project_id,run_id,node_key,node_kind,$2,$3::olympus.step_status,max_attempts,$4,$4,$4 FROM olympus.step WHERE run_id=$5 AND node_key=$6 ORDER BY iteration DESC LIMIT 1").bind(id.as_uuid()).bind(iteration).bind(if ready {"ready"}else{"pending"}).bind(clock.now()).bind(step.run_id.as_uuid()).bind(&node_key).execute(&mut *conn).await?;
            out.created.push(id);
            if ready {
                out.ready.push(id);
            }
        }
        history(&mut *conn,(step, None),actor,clock,"workflow.rework.started",(Some("rejected"),Some("rejected")),serde_json::json!({"schema_version":1,"gate":edge.from,"target":edge.to,"iteration":iteration})).await?;
        return Ok(out);
    }
    let rows = sqlx::query("SELECT DISTINCT ON (node_key) id,node_key,status::text AS status FROM olympus.step WHERE run_id=$1 ORDER BY node_key,iteration DESC").bind(step.run_id.as_uuid()).fetch_all(&mut *conn).await?;
    let mut latest = HashMap::new();
    for row in rows {
        latest.insert(
            row.try_get::<String, _>("node_key")?,
            (
                StepId::from_uuid(row.try_get::<uuid::Uuid, _>("id")?),
                row.try_get::<String, _>("status")?,
            ),
        );
    }
    for id in settlement::ready_nodes(&g, &step.node_key, &latest) {
        sqlx::query("UPDATE olympus.step SET status='ready',available_at=$2,updated_at=$2 WHERE id=$1 AND status='pending'").bind(id.as_uuid()).bind(clock.now()).execute(&mut *conn).await?;
        let mut target = step.clone();
        target.id = id;
        history(
            &mut *conn,
            (&target, None),
            actor,
            clock,
            "workflow.step.ready",
            (Some("pending"), Some("ready")),
            serde_json::json!({"schema_version":1}),
        )
        .await?;
        out.ready.push(id);
    }
    if settlement::all_succeeded(&latest) {
        sqlx::query(
            "UPDATE olympus.run SET status='succeeded',updated_at=$2,finished_at=$2 WHERE id=$1",
        )
        .bind(step.run_id.as_uuid())
        .bind(clock.now())
        .execute(&mut *conn)
        .await?;
        history(
            &mut *conn,
            (step, None),
            actor,
            clock,
            "workflow.run.succeeded",
            (Some("running"), Some("succeeded")),
            serde_json::json!({"schema_version":1}),
        )
        .await?;
        out.run_status = RunStatus::Succeeded;
    }
    Ok(out)
}
