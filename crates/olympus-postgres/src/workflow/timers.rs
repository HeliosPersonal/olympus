use super::{
    receipts::{FailureClass, StepResult},
    reevaluate::{self, RunContext},
    retry::resumes_on_timer,
    transitions::{Settlement, StepRow, settle_and_unblock},
};
use crate::{
    clock::Clock,
    domain::{
        actor::Actor,
        status::{NodeKind, StepStatus},
    },
    ids::{RunId, StepId, new_id},
};
use sqlx::{PgConnection, PgPool, Row};
use uuid::Uuid;

pub use olympus_domain::workflow::timers::TimerKind;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerOutcome {
    Resumed,
    Settled,
    Cancelled,
}
#[derive(Debug)]
pub struct FiredTimer {
    pub timer_id: Uuid,
    pub run_id: RunId,
    pub step_id: StepId,
    pub kind: TimerKind,
    pub outcome: TimerOutcome,
}
#[derive(Debug, thiserror::Error)]
pub enum TimerError {
    #[error("invalid timer limit")]
    InvalidLimit,
    #[error(transparent)]
    Database(#[from] sqlx::Error),
}

pub async fn fire_due(
    pool: &PgPool,
    clock: &dyn Clock,
    limit: i64,
) -> Result<Vec<FiredTimer>, TimerError> {
    fire_due_inner(pool, clock, limit, || async {}).await
}

#[cfg(any(test, feature = "testing"))]
pub async fn fire_due_with_scan_hook<F, Fut>(
    pool: &PgPool,
    clock: &dyn Clock,
    limit: i64,
    hook: F,
) -> Result<Vec<FiredTimer>, TimerError>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    fire_due_inner(pool, clock, limit, hook).await
}

async fn fire_due_inner<F, Fut>(
    pool: &PgPool,
    clock: &dyn Clock,
    limit: i64,
    hook: F,
) -> Result<Vec<FiredTimer>, TimerError>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    if !(1..=500).contains(&limit) {
        return Err(TimerError::InvalidLimit);
    }
    let candidates = sqlx::query("SELECT id,run_id,step_id FROM olympus.timer WHERE state='pending' AND due_at <= $1 ORDER BY due_at,id LIMIT $2")
        .bind(clock.now()).bind(limit).fetch_all(pool).await?;
    hook().await;
    let mut fired = Vec::new();
    for candidate in candidates {
        let due = DueTimer {
            timer_id: candidate.try_get("id")?,
            run_id: RunId::from_uuid(candidate.try_get::<uuid::Uuid, _>("run_id")?),
            step_id: StepId::from_uuid(candidate.try_get::<uuid::Uuid, _>("step_id")?),
        };
        let mut tx = pool.begin().await?;
        // One timer that fails must not stop the others: it is rolled back and stays pending.
        let result = match fire_one(&mut tx, clock, &due).await {
            Ok(timer) => tx.commit().await.map(|()| timer),
            Err(error) => tx.rollback().await.and(Err(error)),
        };
        match result {
            Ok(timer) => fired.extend(timer),
            Err(error) => tracing::warn!(
                timer_id = %due.timer_id,
                run_id = %due.run_id.as_uuid(),
                %error,
                "cannot fire a due timer"
            ),
        }
    }
    Ok(fired)
}

struct DueTimer {
    timer_id: Uuid,
    run_id: RunId,
    step_id: StepId,
}

/// Fires one due timer in the caller's transaction. `None` when another transaction holds it or
/// it is no longer due.
async fn fire_one(
    conn: &mut PgConnection,
    clock: &dyn Clock,
    due: &DueTimer,
) -> Result<Option<FiredTimer>, sqlx::Error> {
    let &DueTimer {
        timer_id,
        run_id,
        step_id,
    } = due;
    let run = sqlx::query("SELECT status::text AS status,status_reason,project_id FROM olympus.run WHERE id=$1 FOR UPDATE SKIP LOCKED")
            .bind(run_id.as_uuid()).fetch_optional(&mut *conn).await?;
    let Some(run) = run else {
        return Ok(None);
    };
    let step = sqlx::query("SELECT id,project_id,run_id,node_key,node_kind::text AS node_kind,iteration,status::text AS status,fencing_token,attempt_count,max_attempts,available_at FROM olympus.step WHERE id=$1 FOR UPDATE SKIP LOCKED")
            .bind(step_id.as_uuid()).fetch_optional(&mut *conn).await?;
    let Some(step) = step else {
        return Ok(None);
    };
    let timer = sqlx::query("SELECT kind::text AS kind FROM olympus.timer WHERE id=$1 AND state='pending' AND due_at <= $2 FOR UPDATE SKIP LOCKED")
            .bind(timer_id).bind(clock.now()).fetch_optional(&mut *conn).await?;
    let Some(timer) = timer else {
        return Ok(None);
    };
    let kind: TimerKind = serde_json::from_value(timer.try_get::<String, _>("kind")?.into())
        .map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
    let status: String = step.try_get("status")?;
    let outcome = match (kind, status.as_str()) {
        (TimerKind::Retry, "blocked") => {
            sqlx::query("UPDATE olympus.step SET status='ready',available_at=$2,updated_at=$2,status_reason=NULL WHERE id=$1").bind(step_id.as_uuid()).bind(clock.now()).execute(&mut *conn).await?;
            let run_status: String = run.try_get("status")?;
            let reason: Option<String> = run.try_get("status_reason")?;
            if run_status == "blocked" && resumes_on_timer(reason.as_deref()) {
                sqlx::query("UPDATE olympus.run SET status='running',status_reason=NULL,updated_at=$2 WHERE id=$1").bind(run_id.as_uuid()).bind(clock.now()).execute(&mut *conn).await?;
                sqlx::query("INSERT INTO olympus.execution_history (id,project_id,run_id,event_name,schema_version,from_status,to_status,actor,payload,occurred_at) SELECT $1,project_id,id,'workflow.run.resumed',1,'blocked','running','system','{}',$2 FROM olympus.run WHERE id=$3").bind(new_id()).bind(clock.now()).bind(run_id.as_uuid()).execute(&mut *conn).await?;
                let resumed = RunContext {
                    project_id: crate::ids::ProjectId::from_uuid(
                        run.try_get::<uuid::Uuid, _>("project_id")?,
                    ),
                    run_id,
                    actor: &Actor::System,
                    now: clock.now(),
                };
                reevaluate::settle(conn, &resumed)
                    .await
                    .map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
            }
            TimerOutcome::Resumed
        }
        (TimerKind::Wake | TimerKind::WaitTimeout, "waiting")
            if step.try_get::<String, _>("node_kind")? == "wait" =>
        {
            let failed = kind == TimerKind::WaitTimeout;
            sqlx::query("UPDATE olympus.step SET status=$2::olympus.step_status,updated_at=$3,finished_at=$3 WHERE id=$1").bind(step_id.as_uuid()).bind(if failed {"failed"} else {"succeeded"}).bind(clock.now()).execute(&mut *conn).await?;
            if failed {
                sqlx::query("UPDATE olympus.attempt SET status='failed',failure_class='permanent',finished_at=$2 WHERE step_id=$1 AND status='suspended'").bind(step_id.as_uuid()).bind(clock.now()).execute(&mut *conn).await?;
                sqlx::query("INSERT INTO olympus.finding (id,project_id,run_id,step_id,kind,severity,summary,created_at) SELECT $1,project_id,run_id,id,'wait_timeout','blocking','wait_timeout',$2 FROM olympus.step WHERE id=$3").bind(new_id()).bind(clock.now()).bind(step_id.as_uuid()).execute(&mut *conn).await?;
            }
            let row = StepRow {
                id: step_id,
                project_id: crate::ids::ProjectId::from_uuid(
                    step.try_get::<uuid::Uuid, _>("project_id")?,
                ),
                run_id,
                node_key: step.try_get("node_key")?,
                node_kind: NodeKind::Wait,
                iteration: step.try_get("iteration")?,
                status: StepStatus::Waiting,
                fencing_token: step.try_get("fencing_token")?,
                attempt_count: step.try_get("attempt_count")?,
                max_attempts: step.try_get("max_attempts")?,
                available_at: step.try_get("available_at")?,
            };
            let result = if failed {
                StepResult::Failed {
                    class: FailureClass::Permanent,
                    message: "wait_timeout".into(),
                }
            } else {
                StepResult::Succeeded
            };
            settle_and_unblock(
                conn,
                clock,
                &Actor::System,
                &row,
                Settlement {
                    result,
                    receipt_id: None,
                    attempt_id: None,
                },
            )
            .await
            .map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
            TimerOutcome::Settled
        }
        _ => TimerOutcome::Cancelled,
    };
    sqlx::query("UPDATE olympus.timer SET state=$2::olympus.timer_state,fired_at=$3 WHERE id=$1")
        .bind(timer_id)
        .bind(if outcome == TimerOutcome::Cancelled {
            "cancelled"
        } else {
            "fired"
        })
        .bind(if outcome == TimerOutcome::Cancelled {
            None
        } else {
            Some(clock.now())
        })
        .execute(&mut *conn)
        .await?;
    if outcome != TimerOutcome::Cancelled {
        sqlx::query("INSERT INTO olympus.execution_history (id,project_id,run_id,step_id,event_name,schema_version,actor,payload,occurred_at) SELECT $1,project_id,run_id,step_id,'workflow.timer.fired',1,'system','{}',$2 FROM olympus.timer WHERE id=$3").bind(new_id()).bind(clock.now()).bind(timer_id).execute(&mut *conn).await?;
    }
    Ok(Some(FiredTimer {
        timer_id,
        run_id,
        step_id,
        kind,
        outcome,
    }))
}
