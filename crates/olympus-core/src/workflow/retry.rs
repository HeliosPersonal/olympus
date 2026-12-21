use super::receipts::FailureClass;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RetryDecision {
    Retry {
        delay_ms: i64,
    },
    Fail,
    Park {
        delay_ms: Option<i64>,
        reason: &'static str,
    },
}

pub fn decide_retry(class: FailureClass, attempt_no: i32, max_attempts: i32) -> RetryDecision {
    match class {
        FailureClass::Transient if attempt_no < max_attempts => {
            let exponent = attempt_no.saturating_sub(1).clamp(0, 6) as u32;
            RetryDecision::Retry {
                delay_ms: (5_000_i64 * (1_i64 << exponent)).min(300_000),
            }
        }
        FailureClass::Transient | FailureClass::Permanent => RetryDecision::Fail,
        FailureClass::QuotaExhausted => RetryDecision::Park {
            delay_ms: Some(900_000),
            reason: "quota_exhausted",
        },
        FailureClass::AuthExpired => RetryDecision::Park {
            delay_ms: None,
            reason: "auth_expired",
        },
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RetryError {
    #[error("run not found")]
    RunNotFound,
    #[error("run is not parked")]
    NotParked,
    #[error(transparent)]
    Database(#[from] sqlx::Error),
}
pub async fn resume_parked_run(
    pool: &sqlx::PgPool,
    clock: &dyn crate::clock::Clock,
    run: crate::ids::RunId,
    actor: &crate::domain::actor::Actor,
) -> Result<(), RetryError> {
    let mut tx = pool.begin().await?;
    let row: Option<(String, Option<String>)> =
        sqlx::query_as("SELECT status::text,status_reason FROM olympus.run WHERE id=$1 FOR UPDATE")
            .bind(run.as_uuid())
            .fetch_optional(&mut *tx)
            .await?;
    let Some((status, reason)) = row else {
        return Err(RetryError::RunNotFound);
    };
    if status != "blocked"
        || !matches!(reason.as_deref(), Some("quota_exhausted" | "auth_expired"))
        || !matches!(actor, crate::domain::actor::Actor::Owner(_))
    {
        return Err(RetryError::NotParked);
    }
    let steps: Vec<crate::ids::StepId> = sqlx::query_scalar("SELECT id FROM olympus.step WHERE run_id=$1 AND status='blocked' AND status_reason IN ('quota_exhausted','auth_expired') ORDER BY id FOR UPDATE").bind(run.as_uuid()).fetch_all(&mut *tx).await?.into_iter().map(crate::ids::StepId::from_uuid).collect();
    for step in steps {
        sqlx::query("UPDATE olympus.step SET status='ready',status_reason=NULL,available_at=$2,updated_at=$2 WHERE id=$1").bind(step.as_uuid()).bind(clock.now()).execute(&mut *tx).await?;
        sqlx::query("UPDATE olympus.timer SET state='cancelled' WHERE step_id=$1 AND kind='retry' AND state='pending'").bind(step.as_uuid()).execute(&mut *tx).await?;
    }
    sqlx::query(
        "UPDATE olympus.run SET status='running',status_reason=NULL,updated_at=$2 WHERE id=$1",
    )
    .bind(run.as_uuid())
    .bind(clock.now())
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO olympus.execution_history (id,project_id,run_id,event_name,schema_version,from_status,to_status,actor,payload,occurred_at) SELECT $1,project_id,id,'workflow.run.resumed',1,'blocked','running',$2,'{}',$3 FROM olympus.run WHERE id=$4").bind(crate::ids::new_id()).bind(actor.as_history_string()).bind(clock.now()).bind(run.as_uuid()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}
