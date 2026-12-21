use crate::{
    clock::Clock,
    domain::actor::Actor,
    ids::{RunId, new_id},
};
use sqlx::{PgConnection, PgPool, Row};

pub const CANCEL_GRACE_MS: i64 = 60_000;
#[derive(Debug, PartialEq, Eq)]
pub enum CancelOutcome {
    Requested { cancelling: bool },
    AlreadyTerminal,
    AlreadyRequested,
}
#[derive(Debug, thiserror::Error)]
pub enum CancelError {
    #[error("run not found")]
    RunNotFound,
    #[error("invalid reason")]
    InvalidReason,
    #[error(transparent)]
    Database(#[from] sqlx::Error),
}
#[allow(clippy::too_many_arguments)]
async fn event(
    conn: &mut PgConnection,
    run: RunId,
    step: Option<uuid::Uuid>,
    name: &str,
    from: &str,
    to: &str,
    cause: &str,
    actor: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO olympus.execution_history (id,project_id,run_id,step_id,event_name,schema_version,from_status,to_status,cause,actor,payload,occurred_at) SELECT $1,project_id,id,$2,$3,1,$4,$5,$6,$7,'{}',$8 FROM olympus.run WHERE id=$9")
        .bind(new_id()).bind(step).bind(name).bind(from).bind(to).bind(cause).bind(actor).bind(now).bind(run.as_uuid()).execute(conn).await?;
    Ok(())
}
pub async fn cancel_run(
    pool: &PgPool,
    clock: &dyn Clock,
    run: RunId,
    actor: &Actor,
    reason: &str,
) -> Result<CancelOutcome, CancelError> {
    if !(1..=500).contains(&reason.chars().count()) {
        return Err(CancelError::InvalidReason);
    }
    let mut tx = pool.begin().await?;
    let status: Option<String> =
        sqlx::query_scalar("SELECT status::text FROM olympus.run WHERE id=$1 FOR UPDATE")
            .bind(run.as_uuid())
            .fetch_optional(&mut *tx)
            .await?;
    let Some(status) = status else {
        return Err(CancelError::RunNotFound);
    };
    if status == "cancelling" {
        return Ok(CancelOutcome::AlreadyRequested);
    }
    if status != "running" && status != "blocked" {
        return Ok(CancelOutcome::AlreadyTerminal);
    }
    let now = clock.now();
    let who = actor.as_history_string();
    sqlx::query("UPDATE olympus.run SET status='cancelling',cancel_requested_at=$2,cancel_reason=$3,updated_at=$2 WHERE id=$1").bind(run.as_uuid()).bind(now).bind(reason).execute(&mut *tx).await?;
    event(
        &mut tx,
        run,
        None,
        "workflow.run.cancel_requested",
        &status,
        "cancelling",
        reason,
        &who,
        now,
    )
    .await?;
    let steps = sqlx::query("SELECT id,status::text AS status FROM olympus.step WHERE run_id=$1 AND status IN ('pending','ready','waiting','blocked') ORDER BY id FOR UPDATE").bind(run.as_uuid()).fetch_all(&mut *tx).await?;
    for row in steps {
        let id: uuid::Uuid = row.try_get("id")?;
        let old: String = row.try_get("status")?;
        sqlx::query(
            "UPDATE olympus.step SET status='cancelled',finished_at=$2,updated_at=$2 WHERE id=$1",
        )
        .bind(id)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE olympus.timer SET state='cancelled' WHERE step_id=$1 AND state='pending'",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE olympus.attempt SET status='cancelled',finished_at=$2 WHERE step_id=$1 AND status='suspended'").bind(id).bind(now).execute(&mut *tx).await?;
        event(
            &mut tx,
            run,
            Some(id),
            "workflow.step.cancelled",
            &old,
            "cancelled",
            reason,
            &who,
            now,
        )
        .await?;
    }
    let cancelling: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM olympus.step WHERE run_id=$1 AND status='claimed')",
    )
    .bind(run.as_uuid())
    .fetch_one(&mut *tx)
    .await?;
    if !cancelling {
        sqlx::query(
            "UPDATE olympus.run SET status='cancelled',updated_at=$2,finished_at=$2 WHERE id=$1",
        )
        .bind(run.as_uuid())
        .bind(now)
        .execute(&mut *tx)
        .await?;
        event(
            &mut tx,
            run,
            None,
            "workflow.run.cancelled",
            "cancelling",
            "cancelled",
            reason,
            &who,
            now,
        )
        .await?;
    }
    tx.commit().await?;
    Ok(CancelOutcome::Requested { cancelling })
}
pub async fn enforce_deadlines(
    pool: &PgPool,
    clock: &dyn Clock,
) -> Result<Vec<RunId>, CancelError> {
    let now = clock.now();
    let candidates: Vec<RunId> = sqlx::query_scalar("SELECT id FROM olympus.run WHERE status='cancelling' AND cancel_requested_at <= $1 ORDER BY id").bind(now - chrono::Duration::milliseconds(CANCEL_GRACE_MS)).fetch_all(pool).await?.into_iter().map(RunId::from_uuid).collect();
    let mut cancelled = Vec::new();
    for run in candidates {
        let mut tx = pool.begin().await?;
        let found: Option<RunId> = sqlx::query_scalar("SELECT id FROM olympus.run WHERE id=$1 AND status='cancelling' AND cancel_requested_at <= $2 FOR UPDATE SKIP LOCKED").bind(run.as_uuid()).bind(now - chrono::Duration::milliseconds(CANCEL_GRACE_MS)).fetch_optional(&mut *tx).await?.map(RunId::from_uuid);
        if found.is_none() {
            continue;
        }
        let steps: Vec<uuid::Uuid> = sqlx::query_scalar("SELECT id FROM olympus.step WHERE run_id=$1 AND status='claimed' ORDER BY id FOR UPDATE").bind(run.as_uuid()).fetch_all(&mut *tx).await?;
        for step in steps {
            sqlx::query("UPDATE olympus.step SET status='cancelled',lease_owner=NULL,lease_expires_at=NULL,finished_at=$2,updated_at=$2 WHERE id=$1").bind(step).bind(now).execute(&mut *tx).await?;
            sqlx::query("UPDATE olympus.attempt SET status='cancelled',finished_at=$2 WHERE step_id=$1 AND status='started'").bind(step).bind(now).execute(&mut *tx).await?;
            event(
                &mut tx,
                run,
                Some(step),
                "workflow.step.cancelled",
                "claimed",
                "cancelled",
                "cancel_deadline",
                "system",
                now,
            )
            .await?;
        }
        sqlx::query(
            "UPDATE olympus.run SET status='cancelled',updated_at=$2,finished_at=$2 WHERE id=$1",
        )
        .bind(run.as_uuid())
        .bind(now)
        .execute(&mut *tx)
        .await?;
        event(
            &mut tx,
            run,
            None,
            "workflow.run.cancelled",
            "cancelling",
            "cancelled",
            "cancel_deadline",
            "system",
            now,
        )
        .await?;
        tx.commit().await?;
        cancelled.push(run);
    }
    Ok(cancelled)
}
