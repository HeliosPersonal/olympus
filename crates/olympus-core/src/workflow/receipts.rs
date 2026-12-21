use super::retry::{RetryDecision, decide_retry};
use super::transitions::{Settlement, StepRow, mapped_step_status, settle_and_unblock};
use crate::{
    clock::Clock,
    domain::{
        actor::Actor,
        status::{AttemptStatus, NodeKind},
    },
    ids::{ArtifactId, AttemptId, new_id},
    storage::claims::{self, ClaimError, ClaimRef},
};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureClass {
    Transient,
    Permanent,
    QuotaExhausted,
    AuthExpired,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepResult {
    Succeeded,
    Failed {
        class: FailureClass,
        message: String,
    },
    Rejected {
        reason: String,
    },
    GatePassed,
    GateFailed {
        reason: String,
    },
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactRef {
    pub artifact_id: ArtifactId,
    pub name: String,
}
#[derive(Debug, Clone)]
pub struct StepReceipt {
    pub claim: ClaimRef,
    pub result: StepResult,
    pub artifacts: Vec<ArtifactRef>,
    pub detail: serde_json::Value,
}
#[derive(Debug)]
pub enum CommitOutcome {
    Committed {
        receipt_id: Uuid,
        unblocked: Vec<crate::ids::StepId>,
        run_status: crate::domain::status::RunStatus,
    },
    Duplicate {
        receipt_id: Uuid,
    },
    Stale,
}
#[derive(Debug, thiserror::Error)]
pub enum CommitError {
    #[error("receipt conflicts with prior result")]
    Conflict,
    #[error("invalid result: {0}")]
    InvalidResult(String),
    #[error("database: {0}")]
    Database(#[from] sqlx::Error),
    #[error("step lock contention exceeded retry limit")]
    LockContended,
    #[error("injected failure")]
    Injected,
}
#[cfg_attr(not(any(test, feature = "testing")), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failpoint {
    AfterReceipt,
    AfterDependents,
    BeforeCommit,
}
#[cfg(any(test, feature = "testing"))]
#[derive(Debug, Clone, Copy)]
pub enum CommitFailpoint {
    AfterReceipt,
    AfterDependents,
    BeforeCommit,
}
#[cfg(any(test, feature = "testing"))]
pub async fn commit_result_with_failpoint(
    pool: &PgPool,
    clock: &dyn Clock,
    actor: &Actor,
    receipt: StepReceipt,
    at: CommitFailpoint,
) -> Result<CommitOutcome, CommitError> {
    execute(
        pool,
        clock,
        actor,
        receipt,
        Some(match at {
            CommitFailpoint::AfterReceipt => Failpoint::AfterReceipt,
            CommitFailpoint::AfterDependents => Failpoint::AfterDependents,
            CommitFailpoint::BeforeCommit => Failpoint::BeforeCommit,
        }),
    )
    .await
}
pub async fn commit_result(
    pool: &PgPool,
    clock: &dyn Clock,
    actor: &Actor,
    receipt: StepReceipt,
) -> Result<CommitOutcome, CommitError> {
    execute(pool, clock, actor, receipt, None).await
}
fn claim_error(e: ClaimError) -> CommitError {
    match e {
        ClaimError::Database(e) => CommitError::Database(e),
        other => CommitError::InvalidResult(other.to_string()),
    }
}
async fn execute(
    pool: &PgPool,
    clock: &dyn Clock,
    actor: &Actor,
    receipt: StepReceipt,
    fail: Option<Failpoint>,
) -> Result<CommitOutcome, CommitError> {
    const MAX_ATTEMPTS: usize = 10;
    for attempt in 0..MAX_ATTEMPTS {
        match execute_once(pool, clock, actor, receipt.clone(), fail).await {
            Err(CommitError::LockContended) if attempt + 1 < MAX_ATTEMPTS => {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            result => return result,
        }
    }
    Err(CommitError::LockContended)
}
async fn execute_once(
    pool: &PgPool,
    clock: &dyn Clock,
    actor: &Actor,
    receipt: StepReceipt,
    fail: Option<Failpoint>,
) -> Result<CommitOutcome, CommitError> {
    let mut tx = pool.begin().await?;
    let run: Option<Uuid> = sqlx::query_scalar("SELECT run_id FROM olympus.step WHERE id=$1")
        .bind(receipt.claim.step_id.as_uuid())
        .fetch_optional(&mut *tx)
        .await?;
    let Some(run) = run else {
        return Ok(CommitOutcome::Stale);
    };
    sqlx::query("SET LOCAL lock_timeout = '100ms'")
        .execute(&mut *tx)
        .await?;
    match sqlx::query("SELECT id FROM olympus.run WHERE id=$1 FOR UPDATE")
        .bind(run)
        .fetch_one(&mut *tx)
        .await
    {
        Ok(_) => {}
        Err(sqlx::Error::Database(error)) if error.code().as_deref() == Some("55P03") => {
            tx.rollback().await?;
            return Err(CommitError::LockContended);
        }
        Err(error) => return Err(error.into()),
    }
    sqlx::query("SET LOCAL lock_timeout = 0")
        .execute(&mut *tx)
        .await?;
    let row = match sqlx::query("SELECT id,project_id,run_id,node_key,node_kind::text AS node_kind,iteration,status::text AS status,fencing_token,attempt_count,max_attempts,available_at FROM olympus.step WHERE id=$1 FOR UPDATE NOWAIT").bind(receipt.claim.step_id.as_uuid()).fetch_one(&mut *tx).await {
        Ok(row) => row,
        Err(sqlx::Error::Database(error)) if error.code().as_deref() == Some("55P03") => {
            tx.rollback().await?;
            return Err(CommitError::LockContended);
        }
        Err(error) => return Err(error.into()),
    };
    let decode = |e| sqlx::Error::Decode(Box::new(e));
    let step = StepRow {
        id: olympus_domain::ids::StepId::from_uuid(row.try_get::<uuid::Uuid, _>("id")?),
        project_id: olympus_domain::ids::ProjectId::from_uuid(
            row.try_get::<uuid::Uuid, _>("project_id")?,
        ),
        run_id: olympus_domain::ids::RunId::from_uuid(row.try_get::<uuid::Uuid, _>("run_id")?),
        node_key: row.try_get("node_key")?,
        node_kind: serde_json::from_value(serde_json::Value::String(row.try_get("node_kind")?))
            .map_err(decode)?,
        iteration: row.try_get("iteration")?,
        status: serde_json::from_value(serde_json::Value::String(row.try_get("status")?))
            .map_err(decode)?,
        fencing_token: row.try_get("fencing_token")?,
        attempt_count: row.try_get("attempt_count")?,
        max_attempts: row.try_get("max_attempts")?,
        available_at: row.try_get("available_at")?,
    };
    let (outcome, class) = match &receipt.result {
        StepResult::Succeeded => ("succeeded", None),
        StepResult::Failed { class, .. } => (
            "failed",
            Some(match class {
                FailureClass::Transient => "transient",
                FailureClass::Permanent => "permanent",
                FailureClass::QuotaExhausted => "quota_exhausted",
                FailureClass::AuthExpired => "auth_expired",
            }),
        ),
        StepResult::Rejected { .. } => ("rejected", None),
        StepResult::GatePassed => ("gate_passed", None),
        StepResult::GateFailed { .. } => ("gate_failed", None),
    };
    if let Some(old) = sqlx::query("SELECT r.id,r.outcome::text AS outcome,r.failure_class FROM olympus.step_receipt r JOIN olympus.attempt a ON a.id=r.attempt_id WHERE a.step_id=$1 AND a.fencing_token=$2").bind(step.id.as_uuid()).bind(receipt.claim.fencing_token).fetch_optional(&mut *tx).await? {
        let old_outcome: String = old.try_get("outcome")?; let old_class: Option<String> = old.try_get("failure_class")?;
        return if old_outcome == outcome && old_class.as_deref() == class { Ok(CommitOutcome::Duplicate { receipt_id: old.try_get("id")? }) } else { Err(CommitError::Conflict) };
    }
    match claims::require_current(&mut tx, &receipt.claim).await {
        Ok(()) => {}
        Err(ClaimError::Stale { .. }) => return Ok(CommitOutcome::Stale),
        Err(e) => return Err(claim_error(e)),
    }
    if (step.node_kind == NodeKind::Gate && matches!(receipt.result, StepResult::Succeeded))
        || (step.node_kind != NodeKind::Gate
            && matches!(
                receipt.result,
                StepResult::GatePassed | StepResult::GateFailed { .. }
            ))
    {
        return Err(CommitError::InvalidResult(
            "result incompatible with node kind".into(),
        ));
    }
    let attempt: AttemptId = AttemptId::from_uuid(sqlx::query_scalar(
        "SELECT id FROM olympus.attempt WHERE step_id=$1 AND fencing_token=$2 AND status='started'",
    )
    .bind(step.id.as_uuid())
    .bind(receipt.claim.fencing_token)
    .fetch_one(&mut *tx)
    .await?);
    let id = new_id();
    let now = clock.now();
    sqlx::query("INSERT INTO olympus.step_receipt (id,project_id,run_id,step_id,attempt_id,fencing_token,outcome,failure_class,detail,recorded_at) VALUES ($1,$2,$3,$4,$5,$6,$7::olympus.receipt_outcome,$8,$9,$10)").bind(id).bind(step.project_id.as_uuid()).bind(step.run_id.as_uuid()).bind(step.id.as_uuid()).bind(attempt.as_uuid()).bind(receipt.claim.fencing_token).bind(outcome).bind(class).bind(&receipt.detail).bind(now).execute(&mut *tx).await?;
    for artifact in &receipt.artifacts {
        sqlx::query("INSERT INTO olympus.step_receipt_artifact (receipt_id,project_id,artifact_id,name) VALUES ($1,$2,$3,$4)").bind(id).bind(step.project_id.as_uuid()).bind(artifact.artifact_id.as_uuid()).bind(&artifact.name).execute(&mut *tx).await?;
    }
    if fail == Some(Failpoint::AfterReceipt) {
        return Err(CommitError::Injected);
    }
    let run_status: String = sqlx::query_scalar("SELECT status::text FROM olympus.run WHERE id=$1")
        .bind(step.run_id.as_uuid())
        .fetch_one(&mut *tx)
        .await?;
    let retry = match &receipt.result {
        StepResult::Failed { class, .. } if run_status == "running" => {
            Some(decide_retry(*class, step.attempt_count, step.max_attempts))
        }
        _ => None,
    };
    let step_status = match retry {
        Some(RetryDecision::Retry { .. }) => crate::domain::status::StepStatus::Ready,
        Some(RetryDecision::Park { .. }) => crate::domain::status::StepStatus::Blocked,
        _ => mapped_step_status(&mut tx, &step, &receipt.result).await?,
    };
    let attempt_status = if matches!(receipt.result, StepResult::Failed { .. }) {
        AttemptStatus::Failed
    } else {
        AttemptStatus::Succeeded
    };
    claims::finish_claim(&mut tx, clock, &receipt.claim, step_status, attempt_status)
        .await
        .map_err(claim_error)?;
    sqlx::query("INSERT INTO olympus.execution_history (id,project_id,run_id,step_id,attempt_id,event_name,schema_version,from_status,to_status,actor,payload,occurred_at) VALUES ($1,$2,$3,$4,$5,'workflow.receipt.recorded',1,'claimed',$6,$7,$8,$9)").bind(new_id()).bind(step.project_id.as_uuid()).bind(step.run_id.as_uuid()).bind(step.id.as_uuid()).bind(attempt.as_uuid()).bind(serde_json::to_value(step_status).expect("step status serializes").as_str().expect("status is string")).bind(actor.as_history_string()).bind(serde_json::json!({"schema_version":1,"receipt_id":id})).bind(now).execute(&mut *tx).await?;
    if step.node_kind == NodeKind::Operation {
        let state = match receipt.result {
            StepResult::Succeeded => Some("confirmed"),
            StepResult::Failed { .. } => Some("failed"),
            _ => None,
        };
        if let Some(state) = state {
            sqlx::query("UPDATE olympus.operation SET state=$2::olympus.operation_state,result=$3,updated_at=$4 WHERE step_id=$1 AND state='reserved'").bind(step.id.as_uuid()).bind(state).bind(&receipt.detail).bind(now).execute(&mut *tx).await?;
        }
    }
    if let Some(decision) = &retry {
        match decision {
            RetryDecision::Retry { delay_ms } => {
                sqlx::query("UPDATE olympus.step SET available_at=$2,finished_at=NULL WHERE id=$1")
                    .bind(step.id.as_uuid())
                    .bind(now + chrono::Duration::milliseconds(*delay_ms))
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("INSERT INTO olympus.execution_history (id,project_id,run_id,step_id,attempt_id,event_name,schema_version,from_status,to_status,actor,payload,occurred_at) VALUES ($1,$2,$3,$4,$5,'workflow.step.retry_scheduled',1,'claimed','ready',$6,$7,$8)").bind(new_id()).bind(step.project_id.as_uuid()).bind(step.run_id.as_uuid()).bind(step.id.as_uuid()).bind(attempt.as_uuid()).bind(actor.as_history_string()).bind(serde_json::json!({"schema_version":1,"delay_ms":delay_ms})).bind(now).execute(&mut *tx).await?;
            }
            RetryDecision::Park { delay_ms, reason } => {
                sqlx::query(
                    "UPDATE olympus.step SET status_reason=$2,finished_at=NULL WHERE id=$1",
                )
                .bind(step.id.as_uuid())
                .bind(reason)
                .execute(&mut *tx)
                .await?;
                sqlx::query("UPDATE olympus.run SET status='blocked',status_reason=$2,updated_at=$3 WHERE id=$1").bind(step.run_id.as_uuid()).bind(reason).bind(now).execute(&mut *tx).await?;
                let kind = if *reason == "auth_expired" {
                    "auth_expired"
                } else {
                    "quota_parked"
                };
                sqlx::query("INSERT INTO olympus.finding (id,project_id,run_id,step_id,attempt_id,kind,severity,summary,created_at) VALUES ($1,$2,$3,$4,$5,$6,'warning',$6,$7)").bind(new_id()).bind(step.project_id.as_uuid()).bind(step.run_id.as_uuid()).bind(step.id.as_uuid()).bind(attempt.as_uuid()).bind(kind).bind(now).execute(&mut *tx).await?;
                if let Some(delay_ms) = delay_ms {
                    sqlx::query("INSERT INTO olympus.timer (id,project_id,run_id,step_id,kind,due_at,created_at) VALUES ($1,$2,$3,$4,'retry',$5,$6)").bind(new_id()).bind(step.project_id.as_uuid()).bind(step.run_id.as_uuid()).bind(step.id.as_uuid()).bind(now + chrono::Duration::milliseconds(*delay_ms)).bind(now).execute(&mut *tx).await?;
                }
            }
            RetryDecision::Fail => {
                if matches!(
                    receipt.result,
                    StepResult::Failed {
                        class: FailureClass::Transient,
                        ..
                    }
                ) && step.attempt_count >= step.max_attempts
                {
                    sqlx::query("INSERT INTO olympus.finding (id,project_id,run_id,step_id,attempt_id,kind,severity,summary,created_at) VALUES ($1,$2,$3,$4,$5,'attempt_ceiling','blocking','attempt_ceiling',$6)").bind(new_id()).bind(step.project_id.as_uuid()).bind(step.run_id.as_uuid()).bind(step.id.as_uuid()).bind(attempt.as_uuid()).bind(now).execute(&mut *tx).await?;
                }
            }
        }
        if !matches!(decision, RetryDecision::Fail) {
            if matches!(
                fail,
                Some(Failpoint::AfterDependents | Failpoint::BeforeCommit)
            ) {
                return Err(CommitError::Injected);
            }
            let status = if matches!(decision, RetryDecision::Park { .. }) {
                crate::domain::status::RunStatus::Blocked
            } else {
                crate::domain::status::RunStatus::Running
            };
            tx.commit().await?;
            return Ok(CommitOutcome::Committed {
                receipt_id: id,
                unblocked: vec![],
                run_status: status,
            });
        }
    }
    let mut unblocked = settle_and_unblock(
        &mut tx,
        clock,
        actor,
        &step,
        Settlement {
            result: receipt.result,
            receipt_id: Some(id),
            attempt_id: Some(attempt),
        },
    )
    .await?;
    if run_status == "cancelling" {
        let remaining: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM olympus.step WHERE run_id=$1 AND status='claimed')",
        )
        .bind(step.run_id.as_uuid())
        .fetch_one(&mut *tx)
        .await?;
        if !remaining {
            unblocked.run_status = crate::domain::status::RunStatus::Cancelled;
            sqlx::query("UPDATE olympus.run SET status='cancelled',finished_at=$2,updated_at=$2 WHERE id=$1").bind(step.run_id.as_uuid()).bind(now).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO olympus.execution_history (id,project_id,run_id,event_name,schema_version,from_status,to_status,actor,payload,occurred_at) VALUES ($1,$2,$3,'workflow.run.cancelled',1,'cancelling','cancelled',$4,'{}',$5)").bind(new_id()).bind(step.project_id.as_uuid()).bind(step.run_id.as_uuid()).bind(actor.as_history_string()).bind(now).execute(&mut *tx).await?;
        }
    }
    if matches!(
        fail,
        Some(Failpoint::AfterDependents | Failpoint::BeforeCommit)
    ) {
        return Err(CommitError::Injected);
    }
    tx.commit().await?;
    Ok(CommitOutcome::Committed {
        receipt_id: id,
        unblocked: unblocked.ready,
        run_status: unblocked.run_status,
    })
}
