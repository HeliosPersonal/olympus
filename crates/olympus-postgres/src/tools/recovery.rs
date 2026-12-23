//! Taking what is due: an open operation whose time has come, else a call that stopped before
//! its reservation. Nothing here waits for a lock.

use chrono::{DateTime, TimeDelta, Utc};
use olympus_app::tools::{Due, ToolCall};
use olympus_domain::{
    ids::{AttemptId, ProjectId, RunId, StepId},
    tools::{ABANDONED_AFTER, ToolRequest},
};
use sqlx::{PgConnection, Row, types::Json};
use uuid::Uuid;

use super::{PgToolLedger, operations};
use crate::storage::StorageError;

/// Candidates that one take looks at.
const CANDIDATES: i64 = 100;
/// After this age a call is not retried after an error of `prepare`.
const GIVE_UP_AFTER: TimeDelta = TimeDelta::seconds(3600);

/// `false` when the run or the step is locked by someone else.
async fn try_lock_step(
    conn: &mut PgConnection,
    run: Uuid,
    step: Uuid,
) -> Result<bool, sqlx::Error> {
    let run_locked: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM olympus.run WHERE id=$1 FOR KEY SHARE SKIP LOCKED")
            .bind(run)
            .fetch_optional(&mut *conn)
            .await?;
    if run_locked.is_none() {
        return Ok(false);
    }
    let step_locked: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM olympus.step WHERE id=$1 FOR UPDATE SKIP LOCKED")
            .bind(step)
            .fetch_optional(conn)
            .await?;
    Ok(step_locked.is_some())
}

/// The call and whether it is too old to be retried.
async fn load(
    conn: &mut PgConnection,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<(ToolCall, bool), sqlx::Error> {
    let row = sqlx::query(
        "SELECT c.id,c.project_id,c.run_id,c.step_id,c.attempt_id,c.request,c.created_at,\
         s.node_key,s.iteration,r.source_revision FROM olympus.tool_call c \
         JOIN olympus.step s ON s.id=c.step_id JOIN olympus.run r ON r.id=c.run_id \
         WHERE c.id=$1",
    )
    .bind(id)
    .fetch_one(conn)
    .await?;
    let Json(request): Json<ToolRequest> = row.try_get("request")?;
    let created_at: DateTime<Utc> = row.try_get("created_at")?;
    let call = ToolCall {
        id: row.try_get("id")?,
        project_id: ProjectId(row.try_get("project_id")?),
        run_id: RunId(row.try_get("run_id")?),
        step_id: StepId(row.try_get("step_id")?),
        attempt_id: AttemptId(row.try_get("attempt_id")?),
        node_key: row.try_get("node_key")?,
        iteration: row.try_get("iteration")?,
        source_revision: row.try_get("source_revision")?,
        request,
    };
    Ok((call, created_at + GIVE_UP_AFTER <= now))
}

/// A row that was taken: its deferral is committed, and the inner error is about it alone.
pub(super) type Taken = Option<Result<Due, sqlx::Error>>;

/// The record and the oldest performing call of a locked operation.
async fn read_operation(
    conn: &mut PgConnection,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<Due, sqlx::Error> {
    let calls: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM olympus.tool_call WHERE operation_id=$1 AND state='performing' \
         ORDER BY created_at,id",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await?;
    let oldest = *calls.first().ok_or(sqlx::Error::RowNotFound)?;
    let row = operations::by_id(conn, id)
        .await?
        .ok_or(sqlx::Error::RowNotFound)?;
    let (call, expired) = load(conn, oldest, now).await?;
    Ok(Due {
        call,
        operation: Some(row.record()),
        last_call: calls.len() == 1,
        expired,
    })
}

impl PgToolLedger {
    pub(super) async fn take_next_due(&self) -> Result<Taken, StorageError> {
        match self.take_operation().await? {
            Some(due) => Ok(Some(due)),
            None => self.take_unreserved().await,
        }
    }

    async fn take_operation(&self) -> Result<Taken, StorageError> {
        let now = self.clock.now();
        let candidates: Vec<(Uuid, Uuid, Uuid)> = sqlx::query_as(
            "SELECT o.id,o.run_id,o.step_id FROM olympus.operation o \
             WHERE o.state IN ('reserved','dispatched','uncertain') AND o.reconcile_after<=$1 \
             AND EXISTS (SELECT 1 FROM olympus.tool_call c \
             WHERE c.operation_id=o.id AND c.state='performing') \
             ORDER BY o.reconcile_after,o.id LIMIT $2",
        )
        .bind(now)
        .bind(CANDIDATES)
        .fetch_all(&self.pool)
        .await?;
        for (id, run, step) in candidates {
            let mut tx = self.pool.begin().await?;
            if !try_lock_step(&mut tx, run, step).await? {
                continue;
            }
            let still_due: Option<Uuid> = sqlx::query_scalar(
                "SELECT id FROM olympus.operation WHERE id=$1 \
                 AND state IN ('reserved','dispatched','uncertain') AND reconcile_after<=$2 \
                 FOR UPDATE SKIP LOCKED",
            )
            .bind(id)
            .bind(now)
            .fetch_optional(&mut *tx)
            .await?;
            if still_due.is_none() {
                continue;
            }
            // Deferred before it is read, so that a broken row does not come back at once.
            sqlx::query("UPDATE olympus.operation SET reconcile_after=$2 WHERE id=$1")
                .bind(id)
                .bind(now + ABANDONED_AFTER)
                .execute(&mut *tx)
                .await?;
            let due = read_operation(&mut tx, id, now).await;
            tx.commit().await?;
            return Ok(Some(due));
        }
        Ok(None)
    }

    async fn take_unreserved(&self) -> Result<Taken, StorageError> {
        let now = self.clock.now();
        let abandoned = now - ABANDONED_AFTER;
        let candidates: Vec<(Uuid, Uuid, Uuid)> = sqlx::query_as(
            "SELECT id,run_id,step_id FROM olympus.tool_call WHERE state='performing' \
             AND operation_id IS NULL AND updated_at<=$1 ORDER BY created_at,id LIMIT $2",
        )
        .bind(abandoned)
        .bind(CANDIDATES)
        .fetch_all(&self.pool)
        .await?;
        for (id, run, step) in candidates {
            let mut tx = self.pool.begin().await?;
            if !try_lock_step(&mut tx, run, step).await? {
                continue;
            }
            let still_due: Option<Uuid> = sqlx::query_scalar(
                "SELECT id FROM olympus.tool_call WHERE id=$1 AND state='performing' \
                 AND operation_id IS NULL AND updated_at<=$2 FOR UPDATE SKIP LOCKED",
            )
            .bind(id)
            .bind(abandoned)
            .fetch_optional(&mut *tx)
            .await?;
            if still_due.is_none() {
                continue;
            }
            sqlx::query("UPDATE olympus.tool_call SET updated_at=$2 WHERE id=$1")
                .bind(id)
                .bind(now)
                .execute(&mut *tx)
                .await?;
            let loaded = load(&mut tx, id, now).await;
            tx.commit().await?;
            return Ok(Some(loaded.map(|(call, expired)| Due {
                call,
                operation: None,
                last_call: true,
                expired,
            })));
        }
        Ok(None)
    }
}
