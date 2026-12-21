use super::{
    graph::WorkflowGraph,
    receipts::{FailureClass, StepResult},
    transitions::{Settlement, StepRow, settle_and_unblock},
};
use crate::{
    clock::Clock,
    domain::{
        actor::Actor,
        status::{NodeKind, StepStatus},
    },
    ids::{ProjectId, RunId, SignalId, StepId, new_id},
    storage::claims::{Claim, ClaimRef, require_current},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{Acquire, PgConnection, PgPool, Row};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalKind {
    Approval,
    Callback,
}
#[derive(Debug, Clone)]
pub struct NewSignal {
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub node_key: String,
    pub iteration: Option<i32>,
    pub correlation_id: String,
    pub kind: SignalKind,
    pub source: Actor,
    pub payload: serde_json::Value,
}
#[derive(Debug, PartialEq, Eq)]
pub enum SignalOutcome {
    Recorded { signal_id: SignalId, consumed: bool },
    Duplicate { signal_id: SignalId },
    AlreadySettled,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RejectReason {
    SourceNotPermitted,
    UnknownRun,
    ForeignProject,
    UnknownNode,
    WrongNodeKind,
    UnknownCorrelation,
}
#[derive(Debug, thiserror::Error)]
pub enum SignalError {
    #[error("signal rejected: {0:?}")]
    Rejected(RejectReason),
    #[error("payload too large")]
    PayloadTooLarge,
    #[error(transparent)]
    Database(#[from] sqlx::Error),
}
#[derive(Debug)]
pub enum BeginWait {
    Consumed {
        signal_id: SignalId,
        step_status: StepStatus,
    },
    Waiting,
}
#[derive(Debug)]
pub struct PendingDecision {
    pub run_id: RunId,
    pub step_id: StepId,
    pub node_key: String,
    pub iteration: i32,
    pub waiting_since: DateTime<Utc>,
    pub approval_scope: Option<String>,
}

async fn history(
    conn: &mut PgConnection,
    run: RunId,
    step: StepId,
    event: &str,
    actor: &str,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO olympus.execution_history (id,project_id,run_id,step_id,event_name,schema_version,actor,payload,occurred_at) SELECT $1,project_id,run_id,id,$2,1,$3,'{}',$4 FROM olympus.step WHERE id=$5 AND run_id=$6").bind(new_id()).bind(event).bind(actor).bind(now).bind(step.as_uuid()).bind(run.as_uuid()).execute(conn).await?;
    Ok(())
}
async fn step_row(conn: &mut PgConnection, id: StepId) -> Result<StepRow, sqlx::Error> {
    let r = sqlx::query("SELECT id,project_id,run_id,node_key,node_kind::text AS node_kind,iteration,status::text AS status,fencing_token,attempt_count,max_attempts,available_at FROM olympus.step WHERE id=$1 FOR UPDATE").bind(id.as_uuid()).fetch_one(conn).await?;
    let decode = |e| sqlx::Error::Decode(Box::new(e));
    Ok(StepRow {
        id: StepId::from_uuid(r.try_get::<uuid::Uuid, _>("id")?),
        project_id: ProjectId::from_uuid(r.try_get::<uuid::Uuid, _>("project_id")?),
        run_id: RunId::from_uuid(r.try_get::<uuid::Uuid, _>("run_id")?),
        node_key: r.try_get("node_key")?,
        node_kind: serde_json::from_value(r.try_get::<String, _>("node_kind")?.into())
            .map_err(decode)?,
        iteration: r.try_get("iteration")?,
        status: serde_json::from_value(r.try_get::<String, _>("status")?.into()).map_err(decode)?,
        fencing_token: r.try_get("fencing_token")?,
        attempt_count: r.try_get("attempt_count")?,
        max_attempts: r.try_get("max_attempts")?,
        available_at: r.try_get("available_at")?,
    })
}
async fn consume(
    conn: &mut PgConnection,
    clock: &dyn Clock,
    step: &StepRow,
    id: SignalId,
) -> Result<StepStatus, SignalError> {
    let r = sqlx::query(
        "SELECT kind::text AS kind,source,payload FROM olympus.signal WHERE id=$1 FOR UPDATE",
    )
    .bind(id.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    let kind: String = r.try_get("kind")?;
    let source: String = r.try_get("source")?;
    let payload: serde_json::Value = r.try_get("payload")?;
    let (result, status) = if kind == "approval" {
        let rejected = payload.get("decision").and_then(|v| v.as_str()) == Some("rejected");
        let decision = if rejected { "rejected" } else { "approved" };
        let auth_time = payload
            .get("auth_time")
            .and_then(|v| v.as_str())
            .and_then(|v| DateTime::parse_from_rfc3339(v).ok())
            .map(|v| v.with_timezone(&Utc));
        sqlx::query("INSERT INTO olympus.approval (id,project_id,run_id,step_id,node_key,decision,subject,decided_by,auth_time,signal_id,decided_at) VALUES ($1,$2,$3,$4,$5,$6::olympus.approval_decision,$7,$8,$9,$10,$11)").bind(new_id()).bind(step.project_id.as_uuid()).bind(step.run_id.as_uuid()).bind(step.id.as_uuid()).bind(&step.node_key).bind(decision).bind(payload.get("subject").cloned().unwrap_or_else(|| serde_json::json!({}))).bind(&source).bind(auth_time).bind(id.as_uuid()).bind(clock.now()).execute(&mut *conn).await?;
        if rejected {
            (
                StepResult::Rejected {
                    reason: "approval_rejected".into(),
                },
                StepStatus::Rejected,
            )
        } else {
            (StepResult::Succeeded, StepStatus::Succeeded)
        }
    } else if payload.get("status").and_then(|v| v.as_str()) == Some("failure") {
        (
            StepResult::Failed {
                class: FailureClass::Permanent,
                message: "callback_failure".into(),
            },
            StepStatus::Failed,
        )
    } else {
        (StepResult::Succeeded, StepStatus::Succeeded)
    };
    let status_name = serde_json::to_value(status)
        .expect("status")
        .as_str()
        .expect("string")
        .to_owned();
    sqlx::query(
        "UPDATE olympus.signal SET state='consumed',consumed_at=$2,consumed_step_id=$3 WHERE id=$1",
    )
    .bind(id.as_uuid())
    .bind(clock.now())
    .bind(step.id.as_uuid())
    .execute(&mut *conn)
    .await?;
    sqlx::query("UPDATE olympus.timer SET state='cancelled' WHERE step_id=$1 AND state='pending' AND kind IN ('wake','wait_timeout')").bind(step.id.as_uuid()).execute(&mut *conn).await?;
    sqlx::query("UPDATE olympus.step SET status=$2::olympus.step_status,finished_at=$3,updated_at=$3 WHERE id=$1").bind(step.id.as_uuid()).bind(status_name).bind(clock.now()).execute(&mut *conn).await?;
    history(
        &mut *conn,
        step.run_id,
        step.id,
        "workflow.signal.consumed",
        &source,
        clock.now(),
    )
    .await?;
    settle_and_unblock(
        conn,
        clock,
        &Actor::System,
        step,
        Settlement {
            result,
            receipt_id: None,
            attempt_id: None,
        },
    )
    .await
    .map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
    Ok(status)
}
pub async fn record_signal(
    pool: &PgPool,
    clock: &dyn Clock,
    sig: NewSignal,
) -> Result<SignalOutcome, SignalError> {
    let bytes = serde_json::to_vec(&sig.payload).map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
    if bytes.len() > 65_536 {
        return Err(SignalError::PayloadTooLarge);
    }
    let mut tx = pool.begin().await?;
    let run = sqlx::query("SELECT r.project_id,w.graph FROM olympus.run r JOIN olympus.workflow_revision w ON w.id=r.workflow_revision_id WHERE r.id=$1 FOR UPDATE OF r").bind(sig.run_id.as_uuid()).fetch_optional(&mut *tx).await?;
    let source_ok = matches!(
        (&sig.kind, &sig.source),
        (SignalKind::Approval, Actor::Owner(_)) | (SignalKind::Callback, Actor::Machine(_))
    );
    let graph: Option<WorkflowGraph> = run
        .as_ref()
        .map(|r| r.try_get::<serde_json::Value, _>("graph"))
        .transpose()?
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
    let node = graph
        .as_ref()
        .and_then(|g| g.nodes.iter().find(|n| n.key == sig.node_key));
    let rejection = if !source_ok {
        Some(RejectReason::SourceNotPermitted)
    } else if run.is_none() {
        Some(RejectReason::UnknownRun)
    } else if run
        .as_ref()
        .expect("run or node was checked above")
        .try_get::<uuid::Uuid, _>("project_id")?
        != sig.project_id.as_uuid()
    {
        Some(RejectReason::ForeignProject)
    } else if node.is_none() {
        Some(RejectReason::UnknownNode)
    } else if !matches!(
        (sig.kind, node.expect("run or node was checked above").kind),
        (SignalKind::Approval, NodeKind::Human) | (SignalKind::Callback, NodeKind::Wait)
    ) {
        Some(RejectReason::WrongNodeKind)
    } else if match sig.kind {
        SignalKind::Approval => sig.correlation_id != "decision",
        SignalKind::Callback => {
            node.expect("run or node was checked above")
                .config
                .get("correlation_id")
                .and_then(|v| v.as_str())
                != Some(sig.correlation_id.as_str())
        }
    } {
        Some(RejectReason::UnknownCorrelation)
    } else {
        None
    };
    if let Some(reason) = rejection {
        let project: Option<ProjectId> =
            sqlx::query_scalar("SELECT id FROM olympus.project WHERE id=$1")
                .bind(sig.project_id.as_uuid())
                .fetch_optional(&mut *tx)
                .await?
                .map(ProjectId::from_uuid);
        sqlx::query("INSERT INTO olympus.audit_event (id,project_id,actor,event_name,schema_version,payload,occurred_at) VALUES ($1,$2,$3,'signal.signal.rejected',1,$4,$5)").bind(new_id()).bind(project.map(|id| id.as_uuid())).bind(sig.source.as_history_string()).bind(serde_json::json!({"schema_version":1,"reason":reason,"run_id":sig.run_id,"node_key":sig.node_key,"correlation_id":sig.correlation_id})).bind(clock.now()).execute(&mut *tx).await?;
        tx.commit().await?;
        return Err(SignalError::Rejected(reason));
    }
    let id: Option<StepId> = sqlx::query_scalar("SELECT id FROM olympus.step WHERE run_id=$1 AND node_key=$2 AND ($3::int IS NULL OR iteration=$3) AND status NOT IN ('succeeded','failed','rejected','cancelled') ORDER BY iteration LIMIT 1").bind(sig.run_id.as_uuid()).bind(&sig.node_key).bind(sig.iteration).fetch_optional(&mut *tx).await?.map(StepId::from_uuid);
    let iteration = if let Some(id) = id {
        let step = step_row(&mut tx, id).await?;
        Some(step.iteration)
    } else {
        sig.iteration
    };
    let existing: Option<SignalId> = sqlx::query_scalar("SELECT id FROM olympus.signal WHERE run_id=$1 AND node_key=$2 AND correlation_id=$3 AND ($4::int IS NULL OR iteration=$4) ORDER BY iteration DESC LIMIT 1").bind(sig.run_id.as_uuid()).bind(&sig.node_key).bind(&sig.correlation_id).bind(iteration).fetch_optional(&mut *tx).await?.map(SignalId::from_uuid);
    if let Some(signal_id) = existing {
        return Ok(SignalOutcome::Duplicate { signal_id });
    }
    let Some(id) = id else {
        return Ok(SignalOutcome::AlreadySettled);
    };
    let step = step_row(&mut tx, id).await?;
    let valid_payload = match sig.kind {
        SignalKind::Approval => matches!(
            sig.payload.get("decision").and_then(|v| v.as_str()),
            Some("approved" | "rejected")
        ),
        SignalKind::Callback => sig
            .payload
            .get("status")
            .is_none_or(|v| matches!(v.as_str(), Some("success" | "failure"))),
    };
    if !valid_payload {
        return Err(SignalError::Database(sqlx::Error::Protocol(
            "invalid signal payload".into(),
        )));
    }
    let signal_id = SignalId(new_id());
    let kind = match sig.kind {
        SignalKind::Approval => "approval",
        SignalKind::Callback => "callback",
    };
    sqlx::query("INSERT INTO olympus.signal (id,project_id,run_id,node_key,iteration,correlation_id,kind,source,payload,payload_sha256,received_at) VALUES ($1,$2,$3,$4,$5,$6,$7::olympus.signal_kind,$8,$9,$10,$11)").bind(signal_id.as_uuid()).bind(sig.project_id.as_uuid()).bind(sig.run_id.as_uuid()).bind(&sig.node_key).bind(step.iteration).bind(&sig.correlation_id).bind(kind).bind(sig.source.as_history_string()).bind(&sig.payload).bind(Sha256::digest(&bytes).to_vec()).bind(clock.now()).execute(&mut *tx).await?;
    history(
        &mut tx,
        sig.run_id,
        id,
        "workflow.signal.received",
        &sig.source.as_history_string(),
        clock.now(),
    )
    .await?;
    let consumed = step.status == StepStatus::Waiting;
    if consumed {
        consume(&mut tx, clock, &step, signal_id).await?;
    }
    tx.commit().await?;
    Ok(SignalOutcome::Recorded {
        signal_id,
        consumed,
    })
}
pub async fn begin_wait(
    conn: &mut PgConnection,
    clock: &dyn Clock,
    claim: &Claim,
) -> Result<BeginWait, SignalError> {
    let mut tx = conn.begin().await?;
    let run_status: String =
        sqlx::query_scalar("SELECT status::text FROM olympus.run WHERE id=$1 FOR UPDATE")
            .bind(claim.run_id.as_uuid())
            .fetch_one(&mut *tx)
            .await?;
    if run_status != "running" {
        return Err(SignalError::Database(sqlx::Error::Protocol(
            "run is not running".into(),
        )));
    }
    let mut step = step_row(&mut tx, claim.step_id).await?;
    require_current(
        &mut tx,
        &ClaimRef {
            step_id: claim.step_id,
            fencing_token: claim.fencing_token,
        },
    )
    .await
    .map_err(|e| sqlx::Error::Protocol(e.to_string()))?;
    let graph: serde_json::Value = sqlx::query_scalar("SELECT w.graph FROM olympus.run r JOIN olympus.workflow_revision w ON w.id=r.workflow_revision_id WHERE r.id=$1").bind(claim.run_id.as_uuid()).fetch_one(&mut *tx).await?;
    let graph: WorkflowGraph =
        serde_json::from_value(graph).map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
    let node = graph
        .nodes
        .iter()
        .find(|n| n.key == claim.node_key)
        .ok_or_else(|| sqlx::Error::Protocol("wait node missing".into()))?;
    sqlx::query("UPDATE olympus.step SET status='waiting',wait_started_at=$2,lease_owner=NULL,lease_expires_at=NULL,updated_at=$2 WHERE id=$1").bind(claim.step_id.as_uuid()).bind(clock.now()).execute(&mut *tx).await?;
    sqlx::query("UPDATE olympus.attempt SET status='suspended',finished_at=$2,lease_expires_at=NULL WHERE id=$1 AND status='started'").bind(claim.attempt_id.as_uuid()).bind(clock.now()).execute(&mut *tx).await?;
    history(
        &mut tx,
        claim.run_id,
        claim.step_id,
        "workflow.step.waiting",
        &format!("orchestrator:{}", claim.worker_id),
        clock.now(),
    )
    .await?;
    step.status = StepStatus::Waiting;
    let correlation = if claim.node_kind == NodeKind::Human {
        Some("decision")
    } else {
        node.config.get("correlation_id").and_then(|v| v.as_str())
    };
    if let Some(correlation) = correlation {
        let signal: Option<SignalId> = sqlx::query_scalar("SELECT id FROM olympus.signal WHERE run_id=$1 AND node_key=$2 AND iteration=$3 AND correlation_id=$4 AND state='received' FOR UPDATE").bind(claim.run_id.as_uuid()).bind(&claim.node_key).bind(claim.iteration).bind(correlation).fetch_optional(&mut *tx).await?.map(SignalId::from_uuid);
        if let Some(signal_id) = signal {
            let step_status = consume(&mut tx, clock, &step, signal_id).await?;
            tx.commit().await?;
            return Ok(BeginWait::Consumed {
                signal_id,
                step_status,
            });
        }
    }
    if claim.node_kind == NodeKind::Wait {
        let (kind, delay) = if let Some(n) = node.config.get("delay_ms").and_then(|v| v.as_i64()) {
            ("wake", n)
        } else {
            (
                "wait_timeout",
                node.config
                    .get("timeout_ms")
                    .and_then(|v| v.as_i64())
                    .ok_or_else(|| sqlx::Error::Protocol("invalid wait config".into()))?,
            )
        };
        sqlx::query("INSERT INTO olympus.timer (id,project_id,run_id,step_id,kind,due_at,created_at) VALUES ($1,$2,$3,$4,$5::olympus.timer_kind,$6,$7)").bind(new_id()).bind(claim.project_id.as_uuid()).bind(claim.run_id.as_uuid()).bind(claim.step_id.as_uuid()).bind(kind).bind(clock.now()+chrono::Duration::milliseconds(delay)).bind(clock.now()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(BeginWait::Waiting)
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
