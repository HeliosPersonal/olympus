//! The end of a performing call: denied, succeeded or failed. Each changes only a `performing`
//! row.

use chrono::{DateTime, Utc};
use olympus_app::tools::{ToolCall, WriteResult};
use olympus_domain::{
    domain::actor::Actor,
    tools::{Operation, ToolDenied},
};
use serde_json::{Value, json};
use sqlx::PgConnection;

use super::{PgToolLedger, audit_event, denial, pull_requests};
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
    call: &ToolCall,
    end: End<'_>,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let finished = sqlx::query(
        "UPDATE olympus.tool_call SET state=$2,denial_reason=$3,result=$4,finished_at=$5,\
         updated_at=$5 WHERE id=$1 AND state='performing'",
    )
    .bind(call.id)
    .bind(end.state)
    .bind(end.denial_reason)
    .bind(end.result)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(finished.rows_affected() == 1)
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
    call: &ToolCall,
    event_name: &'static str,
    extra: Option<(&str, &str)>,
    now: DateTime<Utc>,
) -> Result<(), StorageError> {
    let mut payload = json!({
        "schema_version": 1,
        "call_id": call.id,
        "operation": call.request.operation.kind().as_str(),
        "role": call.request.role.as_str(),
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
        let now = self.clock.now();
        let mut tx = self.pool.begin().await?;
        let end = End {
            state: "denied",
            denial_reason: Some(denied.label()),
            result: None,
        };
        if finish(&mut tx, call, end, now).await? {
            let payload = denial(
                denied,
                &call.request,
                call.run_id.as_uuid(),
                call.attempt_id.as_uuid(),
            );
            let event = "tool.operation.denied";
            audit_event(&mut tx, actor, call.project_id, event, payload, now).await?;
            if let ToolDenied::ProtectedWorkflowChange(paths) = denied {
                finding(&mut tx, call, "blocking", "CI workflow changed", paths, now).await?;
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
        let now = self.clock.now();
        let mut tx = self.pool.begin().await?;
        let mut stored = result.to_json();
        if let WriteResult::Pushed { .. } = result {
            // A later pull request reads the flagged paths of the push from here.
            stored["flagged"] = json!(flagged);
        }
        let end = End {
            state: "succeeded",
            denial_reason: None,
            result: Some(stored),
        };
        if !finish(&mut tx, call, end, now).await? {
            return Ok(());
        }
        call_history(&mut tx, actor, call, "tool.operation.succeeded", None, now).await?;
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

    pub(super) async fn close_failed(
        &self,
        actor: &Actor,
        call: &ToolCall,
        reason: &'static str,
    ) -> Result<(), StorageError> {
        let now = self.clock.now();
        let mut tx = self.pool.begin().await?;
        let end = End {
            state: "failed",
            denial_reason: None,
            result: Some(json!({"failure": reason})),
        };
        if finish(&mut tx, call, end, now).await? {
            let extra = Some(("failure", reason));
            call_history(&mut tx, actor, call, "tool.operation.failed", extra, now).await?;
        }
        tx.commit().await?;
        Ok(())
    }
}
