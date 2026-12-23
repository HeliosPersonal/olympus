use super::reevaluate::{self, RunContext};
use crate::storage::StorageError;

pub use olympus_domain::workflow::retry::{
    RetryDecision, decide_retry, is_park_reason, park_reason, resumes_on_timer,
};
#[derive(Debug, thiserror::Error)]
pub enum RetryError {
    #[error("run not found")]
    RunNotFound,
    #[error("run is not parked")]
    NotParked,
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Storage(#[from] StorageError),
}
pub async fn resume_parked_run(
    pool: &sqlx::PgPool,
    clock: &dyn crate::clock::Clock,
    run: crate::ids::RunId,
    actor: &crate::domain::actor::Actor,
) -> Result<(), RetryError> {
    let mut tx = pool.begin().await?;
    let row: Option<(String, Option<String>, uuid::Uuid)> = sqlx::query_as(
        "SELECT status::text,status_reason,project_id FROM olympus.run WHERE id=$1 FOR UPDATE",
    )
    .bind(run.as_uuid())
    .fetch_optional(&mut *tx)
    .await?;
    let Some((status, reason, project)) = row else {
        return Err(RetryError::RunNotFound);
    };
    if status != "blocked"
        || !is_park_reason(reason.as_deref())
        || !matches!(actor, crate::domain::actor::Actor::Owner(_))
    {
        return Err(RetryError::NotParked);
    }
    let steps: Vec<crate::ids::StepId> = sqlx::query_scalar("SELECT id FROM olympus.step WHERE run_id=$1 AND status='blocked' AND status_reason IN ('quota_exhausted','auth_expired') ORDER BY id FOR UPDATE").bind(run.as_uuid()).fetch_all(&mut *tx).await?.into_iter().map(crate::ids::StepId::from_uuid).collect();
    for step in steps {
        sqlx::query("UPDATE olympus.step SET status='ready',status_reason=NULL,available_at=$2,updated_at=$2 WHERE id=$1").bind(step.as_uuid()).bind(clock.now()).execute(&mut *tx).await?;
        // `fired_at` ends the quota park here, not when it was due.
        sqlx::query("UPDATE olympus.timer SET state='cancelled',fired_at=$2 WHERE step_id=$1 AND kind='retry' AND state='pending'").bind(step.as_uuid()).bind(clock.now()).execute(&mut *tx).await?;
    }
    sqlx::query(
        "UPDATE olympus.run SET status='running',status_reason=NULL,updated_at=$2 WHERE id=$1",
    )
    .bind(run.as_uuid())
    .bind(clock.now())
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO olympus.execution_history (id,project_id,run_id,event_name,schema_version,from_status,to_status,actor,payload,occurred_at) SELECT $1,project_id,id,'workflow.run.resumed',1,'blocked','running',$2,'{}',$3 FROM olympus.run WHERE id=$4").bind(crate::ids::new_id()).bind(actor.as_history_string()).bind(clock.now()).bind(run.as_uuid()).execute(&mut *tx).await?;
    let resumed = RunContext {
        project_id: crate::ids::ProjectId::from_uuid(project),
        run_id: run,
        actor,
        now: clock.now(),
    };
    reevaluate::settle(&mut tx, &resumed).await?;
    tx.commit().await?;
    Ok(())
}

/// Readies the steps that wait for a login and runs a run parked for it. Quota-parked steps
/// keep their timers. Returns `false` for a run that is not parked for a login.
pub async fn resume_auth_expired(
    pool: &sqlx::PgPool,
    clock: &dyn crate::clock::Clock,
    run: crate::ids::RunId,
    actor: &crate::domain::actor::Actor,
) -> Result<bool, RetryError> {
    let mut tx = pool.begin().await?;
    let parked: Option<uuid::Uuid> = sqlx::query_scalar(
        "SELECT project_id FROM olympus.run WHERE id=$1 AND status='blocked' \
         AND status_reason='auth_expired' FOR UPDATE",
    )
    .bind(run.as_uuid())
    .fetch_optional(&mut *tx)
    .await?;
    let Some(project) = parked else {
        return Ok(false);
    };
    let now = clock.now();
    sqlx::query(
        "UPDATE olympus.step SET status='ready',status_reason=NULL,available_at=$2,updated_at=$2 \
         WHERE run_id=$1 AND status='blocked' AND status_reason='auth_expired'",
    )
    .bind(run.as_uuid())
    .bind(now)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE olympus.run SET status='running',status_reason=NULL,updated_at=$2 WHERE id=$1",
    )
    .bind(run.as_uuid())
    .bind(now)
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO olympus.execution_history (id,project_id,run_id,event_name,schema_version,from_status,to_status,actor,payload,occurred_at) VALUES ($1,$2,$3,'workflow.run.resumed',1,'blocked','running',$4,'{}',$5)").bind(crate::ids::new_id()).bind(project).bind(run.as_uuid()).bind(actor.as_history_string()).bind(now).execute(&mut *tx).await?;
    let resumed = RunContext {
        project_id: crate::ids::ProjectId::from_uuid(project),
        run_id: run,
        actor,
        now,
    };
    reevaluate::settle(&mut tx, &resumed).await?;
    tx.commit().await?;
    Ok(true)
}
