//! The operation row of a key: reading it under a lock, reserving it and attaching calls.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_app::tools::{
    CallEnd, DispatchGate, Due, OperationLedger, OperationRecord, Reservation, ToolCall,
    ToolLedgerError, UnreadableRow,
};
use olympus_domain::{
    domain::actor::Actor,
    tools::{ABANDONED_AFTER, BlockReason, operation_key, write_target},
    workflow::operations::OperationState,
};
use serde_json::{Value, json};
use sqlx::{PgConnection, Row as _, postgres::PgRow};
use uuid::Uuid;

use super::{
    PgToolLedger,
    finish::{end_failed, end_succeeded},
    grants::word,
    ledger, lock_step,
};
use crate::{ids::new_id, storage::StorageError};

const COLUMNS: &str = "SELECT id,operation_key,state::text AS state,expected_resource_revision,\
    dispatch_count,blocked_reason,request,result FROM olympus.operation";

/// A locked operation row.
pub(super) struct Row {
    pub id: Uuid,
    pub key: String,
    pub state: OperationState,
    pub expected_revision: String,
    pub dispatch_count: i32,
    pub blocked_reason: Option<String>,
    request: Value,
    result: Option<Value>,
}

impl Row {
    pub fn is_open(&self) -> bool {
        matches!(
            self.state,
            OperationState::Reserved | OperationState::Dispatched | OperationState::Uncertain
        )
    }

    /// A failed key that nothing can have applied, so that it may be reserved again.
    fn is_released(&self) -> bool {
        self.state == OperationState::Failed && self.blocked_reason.is_none()
    }

    pub fn record(&self) -> OperationRecord {
        OperationRecord {
            id: self.id,
            key: self.key.clone(),
            state: self.state,
            expected_revision: self.expected_revision.clone(),
            dispatch_count: self.dispatch_count,
        }
    }
}

fn decode(row: &PgRow) -> Result<Row, sqlx::Error> {
    let expected: Option<String> = row.try_get("expected_resource_revision")?;
    Ok(Row {
        id: row.try_get("id")?,
        key: row.try_get("operation_key")?,
        state: word(row.try_get("state")?)?,
        expected_revision: expected.unwrap_or_default(),
        dispatch_count: row.try_get("dispatch_count")?,
        blocked_reason: row.try_get("blocked_reason")?,
        request: row.try_get("request")?,
        result: row.try_get("result")?,
    })
}

pub(super) async fn by_id(conn: &mut PgConnection, id: Uuid) -> Result<Option<Row>, sqlx::Error> {
    sqlx::query(&format!("{COLUMNS} WHERE id=$1 FOR UPDATE"))
        .bind(id)
        .fetch_optional(conn)
        .await?
        .as_ref()
        .map(decode)
        .transpose()
}

async fn by_key(
    conn: &mut PgConnection,
    call: &ToolCall,
    key: &str,
) -> Result<Option<Row>, sqlx::Error> {
    sqlx::query(&format!(
        "{COLUMNS} WHERE project_id=$1 AND operation_key=$2 FOR UPDATE"
    ))
    .bind(call.project_id.as_uuid())
    .bind(key)
    .fetch_optional(conn)
    .await?
    .as_ref()
    .map(decode)
    .transpose()
}

pub(super) async fn confirm(
    conn: &mut PgConnection,
    id: Uuid,
    result: &Value,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE olympus.operation SET state='confirmed',result=$2,updated_at=$3 WHERE id=$1",
    )
    .bind(id)
    .bind(result)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

fn key_of(call: &ToolCall) -> String {
    let target = write_target(&call.request);
    operation_key(call.run_id, &call.node_key, call.iteration, &target)
}

/// The key of the write of the call. A confirmed write to another repository, which the project
/// had before, keeps its row, and the write to this one gets a key of its own.
async fn current_key(conn: &mut PgConnection, call: &ToolCall) -> Result<String, sqlx::Error> {
    let key = key_of(call);
    let repository = &call.request.repository;
    let elsewhere = by_key(conn, call, &key).await?.is_some_and(|row| {
        row.state == OperationState::Confirmed && row.request["repository"] != json!(repository)
    });
    Ok(if elsewhere {
        format!("{key}:{repository}")
    } else {
        key
    })
}

/// What the row stores of the request.
fn stored_request(call: &ToolCall) -> Value {
    json!({"repository": call.request.repository, "target": write_target(&call.request)})
}

/// A blocking finding of an operation. It holds no text of the provider.
pub(super) async fn finding(
    conn: &mut PgConnection,
    call: &ToolCall,
    key: &str,
    reason: BlockReason,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let detail = json!({
        "operation_key": key,
        "operation": call.request.operation.kind().as_str(),
        "repository": call.request.repository,
    });
    sqlx::query(
        "INSERT INTO olympus.finding (id,project_id,run_id,step_id,attempt_id,kind,severity,\
         summary,detail,created_at) VALUES ($1,$2,$3,$4,$5,$6,'blocking',\
         'tool operation blocked',$7,$8)",
    )
    .bind(new_id())
    .bind(call.project_id.as_uuid())
    .bind(call.run_id.as_uuid())
    .bind(call.step_id.as_uuid())
    .bind(call.attempt_id.as_uuid())
    .bind(reason.as_str())
    .bind(detail)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

async fn is_performing(conn: &mut PgConnection, call: Uuid) -> Result<bool, sqlx::Error> {
    let state: String =
        sqlx::query_scalar("SELECT state FROM olympus.tool_call WHERE id=$1 FOR UPDATE")
            .bind(call)
            .fetch_one(conn)
            .await?;
    Ok(state == "performing")
}

async fn link(
    conn: &mut PgConnection,
    call: Uuid,
    operation: Uuid,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE olympus.tool_call SET operation_id=$2,updated_at=$3 WHERE id=$1")
        .bind(call)
        .bind(operation)
        .bind(now)
        .execute(conn)
        .await?;
    Ok(())
}

/// What a performing call gets from the row that holds its key already.
async fn attach(
    conn: &mut PgConnection,
    actor: &Actor,
    call: &ToolCall,
    row: &Row,
    now: DateTime<Utc>,
) -> Result<Reservation, StorageError> {
    let request = stored_request(call);
    let mismatch = if row.request["repository"] != request["repository"] {
        Some(BlockReason::WrongTarget)
    } else if row.request["target"] != request["target"] {
        Some(BlockReason::PayloadChanged)
    } else {
        None
    };
    let failed = |reason| {
        Reservation::Settled(CallEnd::Failed {
            id: call.id,
            reason,
        })
    };
    if let Some(reason) = mismatch {
        end_failed(conn, actor, &call.into(), reason.as_str(), now).await?;
        finding(conn, call, &row.key, reason, now).await?;
        return Ok(failed(reason.as_str()));
    }
    link(conn, call.id, row.id, now).await?;
    if row.state == OperationState::Confirmed {
        let mut result = row.result.clone().unwrap_or_default();
        end_succeeded(conn, actor, &call.into(), &result, now).await?;
        if let Some(fields) = result.as_object_mut() {
            fields.remove("flagged");
        }
        return Ok(Reservation::Settled(CallEnd::Succeeded {
            id: call.id,
            result,
        }));
    }
    if row.state == OperationState::Failed {
        let reason = BlockReason::ALL
            .into_iter()
            .find(|reason| row.blocked_reason.as_deref() == Some(reason.as_str()))
            .unwrap_or(BlockReason::ReconcileUnverifiable)
            .as_str();
        end_failed(conn, actor, &call.into(), reason, now).await?;
        return Ok(failed(reason));
    }
    Ok(Reservation::Held)
}

impl PgToolLedger {
    async fn attach_to_key(
        &self,
        actor: &Actor,
        call: &ToolCall,
    ) -> Result<Reservation, StorageError> {
        let mut tx = self.pool.begin().await?;
        lock_step(&mut tx, call.run_id.as_uuid(), call.step_id.as_uuid()).await?;
        let key = current_key(&mut tx, call).await?;
        let row = by_key(&mut tx, call, &key).await?;
        if !is_performing(&mut tx, call.id).await? {
            return Ok(Reservation::Held);
        }
        let Some(row) = row.filter(|row| !row.is_released()) else {
            return Ok(Reservation::Absent);
        };
        let now = self.clock.now();
        let reservation = attach(&mut tx, actor, call, &row, now).await?;
        tx.commit().await?;
        Ok(reservation)
    }

    async fn reserve_key(
        &self,
        actor: &Actor,
        call: &ToolCall,
        expected_revision: &str,
    ) -> Result<Reservation, StorageError> {
        let kind = format!("tool_{}", call.request.operation.kind().as_str());
        let mut tx = self.pool.begin().await?;
        lock_step(&mut tx, call.run_id.as_uuid(), call.step_id.as_uuid()).await?;
        let key = current_key(&mut tx, call).await?;
        let now = self.clock.now();
        let id = new_id();
        let inserted = sqlx::query(
            "INSERT INTO olympus.operation (id,project_id,run_id,step_id,operation_key,kind,\
             expected_resource_revision,state,request,reconcile_after,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,'reserved',$8,$9,$10,$10) \
             ON CONFLICT (project_id,operation_key) DO NOTHING",
        )
        .bind(id)
        .bind(call.project_id.as_uuid())
        .bind(call.run_id.as_uuid())
        .bind(call.step_id.as_uuid())
        .bind(&key)
        .bind(&kind)
        .bind(expected_revision)
        .bind(stored_request(call))
        .bind(now + ABANDONED_AFTER)
        .bind(now)
        .execute(&mut *tx)
        .await?
        .rows_affected()
            == 1;
        let held = if inserted {
            None
        } else {
            by_key(&mut tx, call, &key).await?
        };
        // Dropping the transaction takes the new row back: no row without a call.
        if !is_performing(&mut tx, call.id).await? {
            return Ok(Reservation::Held);
        }
        let id = match held {
            Some(row) if row.is_released() => {
                sqlx::query(
                    "UPDATE olympus.operation SET state='reserved',dispatch_count=0,request=$2,\
                     step_id=$3,kind=$4,expected_resource_revision=$5,reconcile_after=$6,\
                     updated_at=$7,result=NULL,dispatched_at=NULL,unverifiable_reported=false \
                     WHERE id=$1",
                )
                .bind(row.id)
                .bind(stored_request(call))
                .bind(call.step_id.as_uuid())
                .bind(&kind)
                .bind(expected_revision)
                .bind(now + ABANDONED_AFTER)
                .bind(now)
                .execute(&mut *tx)
                .await?;
                row.id
            }
            Some(row) => {
                let reservation = attach(&mut tx, actor, call, &row, now).await?;
                tx.commit().await?;
                return Ok(reservation);
            }
            None => id,
        };
        link(&mut tx, call.id, id, now).await?;
        tx.commit().await?;
        Ok(Reservation::Fresh(OperationRecord {
            id,
            key,
            state: OperationState::Reserved,
            expected_revision: expected_revision.to_owned(),
            dispatch_count: 0,
        }))
    }
}

#[async_trait]
impl OperationLedger for PgToolLedger {
    async fn join(&self, actor: &Actor, call: &ToolCall) -> Result<Reservation, ToolLedgerError> {
        self.attach_to_key(actor, call).await.map_err(ledger)
    }

    async fn reserve(
        &self,
        actor: &Actor,
        call: &ToolCall,
        expected_revision: &str,
    ) -> Result<Reservation, ToolLedgerError> {
        self.reserve_key(actor, call, expected_revision)
            .await
            .map_err(ledger)
    }

    async fn mark_dispatched(
        &self,
        actor: &Actor,
        call: &ToolCall,
        operation: &OperationRecord,
    ) -> Result<DispatchGate, ToolLedgerError> {
        self.count_send(actor, call, operation)
            .await
            .map_err(ledger)
    }

    async fn mark_uncertain(
        &self,
        call: &ToolCall,
        operation: &OperationRecord,
    ) -> Result<(), ToolLedgerError> {
        self.set_uncertain(call, operation).await.map_err(ledger)
    }

    async fn refused(
        &self,
        actor: &Actor,
        call: &ToolCall,
        operation: &OperationRecord,
        reason: &'static str,
    ) -> Result<bool, ToolLedgerError> {
        self.release(actor, call, operation, reason)
            .await
            .map_err(ledger)
    }

    async fn mark_unreadable(
        &self,
        actor: &Actor,
        call: &ToolCall,
        operation: &OperationRecord,
    ) -> Result<(), ToolLedgerError> {
        // A finding holds no actor, and nothing else is written here.
        let _ = actor;
        self.set_unreadable(call, operation).await.map_err(ledger)
    }

    async fn block(
        &self,
        actor: &Actor,
        call: &ToolCall,
        operation: &OperationRecord,
        reason: BlockReason,
    ) -> Result<bool, ToolLedgerError> {
        self.block_key(actor, call, operation, reason)
            .await
            .map_err(ledger)
    }

    async fn take_due(&self, actor: &Actor) -> Result<Option<Due>, ToolLedgerError> {
        // Taking a row writes no event.
        let _ = actor;
        match self.take_next_due().await.map_err(ledger)? {
            None => Ok(None),
            Some(Ok(due)) => Ok(Some(due)),
            Some(Err(error)) => Err(ledger(UnreadableRow(Box::new(error)))),
        }
    }
}
