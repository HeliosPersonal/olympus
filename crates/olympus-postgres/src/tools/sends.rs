//! The changes of an open operation around its writes: counting a send, its outcome, a block
//! and a denial.

use chrono::{DateTime, Utc};
use olympus_app::tools::{DispatchGate, OperationRecord, ToolCall};
use olympus_domain::{
    domain::actor::Actor,
    tools::{ABANDONED_AFTER, BlockReason, Operation, SETTLE_AFTER, ToolDenied},
    workflow::operations::OperationState,
};
use serde_json::json;
use sqlx::{PgConnection, Postgres, Row, Transaction};
use uuid::Uuid;

use super::{
    PgToolLedger,
    finish::{end_denied, fail_calls},
    lock_step, operations,
    submit::{Step, newest_push, standing},
};
use crate::storage::StorageError;

/// A transaction with the locks of a call and its open operation, only while the record still
/// describes it.
async fn guard(
    ledger: &PgToolLedger,
    call: &ToolCall,
    record: &OperationRecord,
) -> Result<Option<(Transaction<'static, Postgres>, operations::Row)>, sqlx::Error> {
    let mut tx = ledger.pool.begin().await?;
    lock_step(&mut tx, call.run_id.as_uuid(), call.step_id.as_uuid()).await?;
    let row = operations::by_id(&mut tx, record.id).await?;
    let performs: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM olympus.tool_call \
         WHERE id=$1 AND operation_id=$2 AND state='performing' FOR UPDATE",
    )
    .bind(call.id)
    .bind(record.id)
    .fetch_optional(&mut *tx)
    .await?;
    Ok(row
        .filter(|row| {
            performs.is_some() && row.is_open() && row.dispatch_count == record.dispatch_count
        })
        .map(|row| (tx, row)))
}

async fn reconcile_at(
    conn: &mut PgConnection,
    id: Uuid,
    at: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE olympus.operation SET reconcile_after=$2,updated_at=$3 WHERE id=$1")
        .bind(id)
        .bind(at)
        .bind(now)
        .execute(conn)
        .await?;
    Ok(())
}

async fn uncertain(
    conn: &mut PgConnection,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE olympus.operation SET state='uncertain',reconcile_after=$2,updated_at=$3 \
         WHERE id=$1",
    )
    .bind(id)
    .bind(now + SETTLE_AFTER)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

/// Ends the operation as failed: released without a reason, else blocked for good.
async fn fail_operation(
    conn: &mut PgConnection,
    id: Uuid,
    blocked: Option<BlockReason>,
    failure: &str,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE olympus.operation SET state='failed',blocked_reason=$2,result=$3,updated_at=$4 \
         WHERE id=$1",
    )
    .bind(id)
    .bind(blocked.map(|reason| reason.as_str()))
    .bind(json!({"failure": failure}))
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

/// Blocks the key for good: the finding and every performing call of the operation.
async fn block_locked(
    conn: &mut PgConnection,
    actor: &Actor,
    call: &ToolCall,
    operation: &operations::Row,
    reason: BlockReason,
    now: DateTime<Utc>,
) -> Result<(), StorageError> {
    let failure = reason.as_str();
    fail_operation(conn, operation.id, Some(reason), failure, now).await?;
    // An unreadable target has this finding already.
    let reported: bool =
        sqlx::query_scalar("SELECT unverifiable_reported FROM olympus.operation WHERE id=$1")
            .bind(operation.id)
            .fetch_one(&mut *conn)
            .await?;
    if !(reported && reason == BlockReason::ReconcileUnverifiable) {
        operations::finding(conn, call, &operation.key, reason, now).await?;
    }
    fail_calls(conn, actor, operation.id, failure, now).await?;
    Ok(())
}

/// Whether the call may not be sent because a newer head was pushed since its submission.
async fn is_superseded(conn: &mut PgConnection, call: &ToolCall) -> Result<bool, sqlx::Error> {
    let Operation::CiStart { head_sha, .. } = &call.request.operation else {
        return Ok(false);
    };
    let run = call.run_id.as_uuid();
    let request = &call.request;
    let newest = newest_push(conn, run, request.role, &request.repository).await?;
    Ok(newest.is_none_or(|(head, _)| head != *head_sha))
}

/// The denial rule: only this call is denied. The operation stays for the other calls, else it
/// is released, or blocked when a send may still arrive.
pub(super) async fn deny_linked(
    conn: &mut PgConnection,
    actor: &Actor,
    call: &ToolCall,
    operation: &operations::Row,
    denied: &ToolDenied,
    now: DateTime<Utc>,
) -> Result<(), StorageError> {
    if !end_denied(conn, actor, call, denied, now).await? || !operation.is_open() {
        return Ok(());
    }
    let others: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM olympus.tool_call \
         WHERE operation_id=$1 AND state='performing')",
    )
    .bind(operation.id)
    .fetch_one(&mut *conn)
    .await?;
    if others {
        reconcile_at(conn, operation.id, now + SETTLE_AFTER, now).await?;
    } else if operation.dispatch_count == 0 {
        fail_operation(conn, operation.id, None, denied.label(), now).await?;
    } else {
        let reason = BlockReason::ReconcileUnverifiable;
        fail_operation(conn, operation.id, Some(reason), reason.as_str(), now).await?;
        operations::finding(conn, call, &operation.key, reason, now).await?;
    }
    Ok(())
}

impl PgToolLedger {
    pub(super) async fn count_send(
        &self,
        actor: &Actor,
        call: &ToolCall,
        record: &OperationRecord,
    ) -> Result<DispatchGate, StorageError> {
        let Some((mut tx, operation)) = guard(self, call, record).await? else {
            return Ok(DispatchGate::Taken);
        };
        let held = sqlx::query("SELECT grant_id,fencing_token FROM olympus.tool_call WHERE id=$1")
            .bind(call.id)
            .fetch_one(&mut *tx)
            .await?;
        let step = Step {
            id: call.step_id.as_uuid(),
            attempt: call.attempt_id.as_uuid(),
            grant: held.try_get("grant_id")?,
            fencing_token: held.try_get("fencing_token")?,
        };
        let now = self.clock.now();
        if let Some(denied) = standing(&mut tx, &step, now).await?.denied {
            deny_linked(&mut tx, actor, call, &operation, &denied, now).await?;
            tx.commit().await?;
            return Ok(DispatchGate::Denied(denied));
        }
        if is_superseded(&mut tx, call).await? {
            let reason = BlockReason::ExternalStateDiverged;
            block_locked(&mut tx, actor, call, &operation, reason, now).await?;
            tx.commit().await?;
            return Ok(DispatchGate::Blocked(reason));
        }
        sqlx::query(
            "UPDATE olympus.operation SET state='dispatched',dispatch_count=dispatch_count+1,\
             dispatched_at=$2,reconcile_after=$3,updated_at=$2 WHERE id=$1",
        )
        .bind(operation.id)
        .bind(now)
        .bind(now + ABANDONED_AFTER)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(DispatchGate::Go(OperationRecord {
            state: OperationState::Dispatched,
            dispatch_count: operation.dispatch_count + 1,
            ..operation.record()
        }))
    }

    pub(super) async fn set_uncertain(
        &self,
        call: &ToolCall,
        record: &OperationRecord,
    ) -> Result<(), StorageError> {
        let Some((mut tx, operation)) = guard(self, call, record).await? else {
            return Ok(());
        };
        uncertain(&mut tx, operation.id, self.clock.now()).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Only before the second send: after it, the first one may still have been applied.
    pub(super) async fn release(
        &self,
        actor: &Actor,
        call: &ToolCall,
        record: &OperationRecord,
        reason: &'static str,
    ) -> Result<bool, StorageError> {
        let Some((mut tx, operation)) = guard(self, call, record).await? else {
            return Ok(false);
        };
        if operation.dispatch_count > 1 {
            return Ok(false);
        }
        let now = self.clock.now();
        fail_operation(&mut tx, operation.id, None, reason, now).await?;
        fail_calls(&mut tx, actor, operation.id, reason, now).await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Writes its finding once per reservation.
    pub(super) async fn set_unreadable(
        &self,
        call: &ToolCall,
        record: &OperationRecord,
    ) -> Result<(), StorageError> {
        let Some((mut tx, operation)) = guard(self, call, record).await? else {
            return Ok(());
        };
        let now = self.clock.now();
        uncertain(&mut tx, operation.id, now).await?;
        let first = sqlx::query(
            "UPDATE olympus.operation SET unverifiable_reported=true \
             WHERE id=$1 AND NOT unverifiable_reported",
        )
        .bind(operation.id)
        .execute(&mut *tx)
        .await?
        .rows_affected()
            == 1;
        if first {
            let reason = BlockReason::ReconcileUnverifiable;
            operations::finding(&mut tx, call, &operation.key, reason, now).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub(super) async fn block_key(
        &self,
        actor: &Actor,
        call: &ToolCall,
        record: &OperationRecord,
        reason: BlockReason,
    ) -> Result<bool, StorageError> {
        let Some((mut tx, operation)) = guard(self, call, record).await? else {
            return Ok(false);
        };
        let now = self.clock.now();
        block_locked(&mut tx, actor, call, &operation, reason, now).await?;
        tx.commit().await?;
        Ok(true)
    }
}
