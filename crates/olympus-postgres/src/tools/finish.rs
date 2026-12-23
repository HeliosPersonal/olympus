//! The end of a performing call: denied, succeeded or failed. Each changes only a `performing`
//! row.

use chrono::{DateTime, Utc};
use olympus_app::tools::{ToolCall, WriteResult};
use olympus_domain::{
    domain::actor::Actor,
    ids::{AttemptId, ProjectId, RunId, StepId},
    tools::{Operation, ToolDenied},
};
use serde_json::{Value, json};
use sqlx::{PgConnection, Row};
use uuid::Uuid;

use super::{PgToolLedger, audit_event, denial, lock_step, operations, pull_requests, sends};
use crate::{
    ids::new_id,
    storage::{
        StorageError,
        history::{self, NewHistory},
    },
};

const MAX_FINDING_PATHS: usize = 100;

/// What a finished call writes to its row.
struct End<'a> {
    state: &'static str,
    denial_reason: Option<&'a str>,
    result: Option<Value>,
}

/// `false` when the call is not performing, so that nothing else may be written.
async fn finish(
    conn: &mut PgConnection,
    call: Uuid,
    end: End<'_>,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let finished = sqlx::query(
        "UPDATE olympus.tool_call SET state=$2,denial_reason=$3,result=$4,finished_at=$5,\
         updated_at=$5 WHERE id=$1 AND state='performing'",
    )
    .bind(call)
    .bind(end.state)
    .bind(end.denial_reason)
    .bind(end.result)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(finished.rows_affected() == 1)
}

/// What the history of a call names.
pub(super) struct CallRef {
    id: Uuid,
    project_id: ProjectId,
    run_id: RunId,
    step_id: StepId,
    attempt_id: AttemptId,
    operation: String,
    role: String,
}

impl From<&ToolCall> for CallRef {
    fn from(call: &ToolCall) -> Self {
        Self {
            id: call.id,
            project_id: call.project_id,
            run_id: call.run_id,
            step_id: call.step_id,
            attempt_id: call.attempt_id,
            operation: call.request.operation.kind().as_str().to_owned(),
            role: call.request.role.as_str().to_owned(),
        }
    }
}

/// The performing calls of an operation, oldest first and locked.
async fn calls_of(conn: &mut PgConnection, operation: Uuid) -> Result<Vec<CallRef>, sqlx::Error> {
    sqlx::query(
        "SELECT id,project_id,run_id,step_id,attempt_id,operation,role FROM olympus.tool_call \
         WHERE operation_id=$1 AND state='performing' ORDER BY created_at,id FOR UPDATE",
    )
    .bind(operation)
    .fetch_all(conn)
    .await?
    .iter()
    .map(|row| {
        Ok(CallRef {
            id: row.try_get("id")?,
            project_id: ProjectId(row.try_get("project_id")?),
            run_id: RunId(row.try_get("run_id")?),
            step_id: StepId(row.try_get("step_id")?),
            attempt_id: AttemptId(row.try_get("attempt_id")?),
            operation: row.try_get("operation")?,
            role: row.try_get("role")?,
        })
    })
    .collect()
}

/// Ends a performing call as succeeded with its history.
pub(super) async fn end_succeeded(
    conn: &mut PgConnection,
    actor: &Actor,
    call: &CallRef,
    result: &Value,
    now: DateTime<Utc>,
) -> Result<bool, StorageError> {
    let end = End {
        state: "succeeded",
        denial_reason: None,
        result: Some(result.clone()),
    };
    let ended = finish(conn, call.id, end, now).await?;
    if ended {
        call_history(conn, actor, call, "tool.operation.succeeded", None, now).await?;
    }
    Ok(ended)
}

/// Ends a performing call as failed with its history.
pub(super) async fn end_failed(
    conn: &mut PgConnection,
    actor: &Actor,
    call: &CallRef,
    reason: &str,
    now: DateTime<Utc>,
) -> Result<(), StorageError> {
    let end = End {
        state: "failed",
        denial_reason: None,
        result: Some(json!({"failure": reason})),
    };
    if finish(conn, call.id, end, now).await? {
        let extra = Some(("failure", reason));
        call_history(conn, actor, call, "tool.operation.failed", extra, now).await?;
    }
    Ok(())
}

/// Fails every performing call of an operation.
pub(super) async fn fail_calls(
    conn: &mut PgConnection,
    actor: &Actor,
    operation: Uuid,
    reason: &str,
    now: DateTime<Utc>,
) -> Result<(), StorageError> {
    for call in calls_of(conn, operation).await? {
        end_failed(conn, actor, &call, reason, now).await?;
    }
    Ok(())
}

/// Ends one call as denied, with its audit event.
pub(super) async fn end_denied(
    conn: &mut PgConnection,
    actor: &Actor,
    call: &ToolCall,
    denied: &ToolDenied,
    now: DateTime<Utc>,
) -> Result<bool, StorageError> {
    let end = End {
        state: "denied",
        denial_reason: Some(denied.label()),
        result: None,
    };
    if !finish(conn, call.id, end, now).await? {
        return Ok(false);
    }
    let payload = denial(
        denied,
        &call.request,
        call.run_id.as_uuid(),
        call.attempt_id.as_uuid(),
    );
    let event = "tool.operation.denied";
    audit_event(conn, actor, call.project_id, event, payload, now).await?;
    if let ToolDenied::ProtectedWorkflowChange(paths) = denied {
        finding(conn, call, "blocking", "CI workflow changed", paths, now).await?;
    }
    Ok(true)
}

/// Adds a finding about protected paths.
async fn finding(
    conn: &mut PgConnection,
    call: &ToolCall,
    severity: &'static str,
    summary: &'static str,
    paths: &[String],
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let head_sha = match &call.request.operation {
        Operation::GitPush { head_sha } | Operation::CiStart { head_sha, .. } => Some(head_sha),
        Operation::PrOpen { .. } | Operation::PrUpdate { .. } => None,
    };
    let paths = &paths[..paths.len().min(MAX_FINDING_PATHS)];
    sqlx::query(
        "INSERT INTO olympus.finding (id,project_id,run_id,step_id,attempt_id,kind,severity,\
         summary,detail,created_at) VALUES ($1,$2,$3,$4,$5,'protected_path_change',\
         $6::olympus.finding_severity,$7,$8,$9)",
    )
    .bind(new_id())
    .bind(call.project_id.as_uuid())
    .bind(call.run_id.as_uuid())
    .bind(call.step_id.as_uuid())
    .bind(call.attempt_id.as_uuid())
    .bind(severity)
    .bind(summary)
    .bind(json!({"paths": paths, "head_sha": head_sha}))
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

/// A history event of the call. `extra` holds the fields beside the call itself.
async fn call_history(
    conn: &mut PgConnection,
    actor: &Actor,
    call: &CallRef,
    event_name: &'static str,
    extra: Option<(&str, &str)>,
    now: DateTime<Utc>,
) -> Result<(), StorageError> {
    let mut payload = json!({
        "schema_version": 1,
        "call_id": call.id,
        "operation": call.operation,
        "role": call.role,
    });
    if let Some((key, value)) = extra {
        payload[key] = Value::from(value);
    }
    let event = NewHistory {
        project_id: call.project_id,
        run_id: call.run_id,
        step_id: Some(call.step_id),
        attempt_id: Some(call.attempt_id),
        event_name,
        from_status: None,
        to_status: None,
        cause: None,
        actor: actor.clone(),
        payload,
        occurred_at: now,
    };
    history::append(conn, &event).await?;
    Ok(())
}

impl PgToolLedger {
    pub(super) async fn refuse(
        &self,
        actor: &Actor,
        call: &ToolCall,
        denied: &ToolDenied,
    ) -> Result<(), StorageError> {
        let mut tx = self.pool.begin().await?;
        let operation = locked_operation(&mut tx, call).await?;
        let now = self.clock.now();
        match operation {
            None => {
                end_denied(&mut tx, actor, call, denied, now).await?;
            }
            Some(operation) => {
                sends::deny_linked(&mut tx, actor, call, &operation, denied, now).await?;
            }
        }
        tx.commit().await?;
        Ok(())
    }

    pub(super) async fn succeed(
        &self,
        actor: &Actor,
        call: &ToolCall,
        result: &WriteResult,
        flagged: &[String],
    ) -> Result<(), StorageError> {
        let mut tx = self.pool.begin().await?;
        let operation = locked_operation(&mut tx, call).await?;
        let now = self.clock.now();
        if operation.as_ref().is_some_and(|row| !row.is_open()) {
            return Ok(());
        }
        let mut stored = result.to_json();
        if let WriteResult::Pushed { .. } = result {
            // A later pull request reads the flagged paths of the push from here.
            stored["flagged"] = json!(flagged);
        }
        if !end_succeeded(&mut tx, actor, &call.into(), &stored, now).await? {
            return Ok(());
        }
        if let Some(operation) = operation {
            operations::confirm(&mut tx, operation.id, &stored, now).await?;
            for other in calls_of(&mut tx, operation.id).await? {
                end_succeeded(&mut tx, actor, &other, &stored, now).await?;
            }
        }
        match result {
            WriteResult::Pushed { head_sha, .. } => {
                if !flagged.is_empty() {
                    let summary = "protected paths changed";
                    finding(&mut tx, call, "warning", summary, flagged, now).await?;
                }
                pull_requests::pushed(&mut tx, call, head_sha, flagged, now).await?;
            }
            WriteResult::Opened(info) => {
                pull_requests::opened(&mut tx, actor, call, info, now).await?;
            }
            WriteResult::Updated(info) => {
                pull_requests::updated(&mut tx, call, info, now).await?;
            }
            WriteResult::CiStarted { .. } => {}
        }
        tx.commit().await?;
        Ok(())
    }

    /// Only before the reservation.
    pub(super) async fn close_failed(
        &self,
        actor: &Actor,
        call: &ToolCall,
        reason: &'static str,
    ) -> Result<(), StorageError> {
        let mut tx = self.pool.begin().await?;
        let operation = locked_operation(&mut tx, call).await?;
        let now = self.clock.now();
        if operation.is_none() {
            end_failed(&mut tx, actor, &call.into(), reason, now).await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

/// Takes the locks of the step of the call and of its operation, when it has one. The link
/// cannot change while the step is locked.
async fn locked_operation(
    conn: &mut PgConnection,
    call: &ToolCall,
) -> Result<Option<operations::Row>, sqlx::Error> {
    lock_step(conn, call.run_id.as_uuid(), call.step_id.as_uuid()).await?;
    let linked: Option<Uuid> =
        sqlx::query_scalar("SELECT operation_id FROM olympus.tool_call WHERE id=$1")
            .bind(call.id)
            .fetch_one(&mut *conn)
            .await?;
    match linked {
        Some(id) => operations::by_id(conn, id).await,
        None => Ok(None),
    }
}
