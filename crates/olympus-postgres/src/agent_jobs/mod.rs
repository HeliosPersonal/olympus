//! PostgreSQL ledger of agent Jobs, their grants and their provider accounts.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_app::{
    agent_jobs::ports::{
        DeferReason, JobInputs, JobLedger, JobLedgerError, JobRequest, JobRow, JobState,
        Reservation,
    },
    execution::Claim,
};
use olympus_domain::{
    agent_contract::AdapterFailure,
    agent_jobs::AttemptOutcome,
    clock::SharedClock,
    domain::actor::Actor,
    ids::{ArtifactId, AttemptId, ProjectId, RunId, StepId},
    storage::claims::ClaimRef,
};
use serde_json::json;
use sqlx::{PgConnection, PgPool, Row, postgres::PgRow};
use uuid::Uuid;

use crate::storage::{
    StorageError,
    audit::{self, NewAudit},
};

mod admin;
mod charge;
mod defer;
mod reserve;

pub use admin::PgJobAdmin;

/// A [`JobRow`] of the Job `j`, for [`decode`].
const SELECT_JOB: &str = "SELECT j.attempt_id,j.project_id,j.run_id,j.step_id,j.job_name,\
    j.operation_key,a.secret_ref,j.image,j.egress_revision,j.state,j.created_at \
    FROM olympus.agent_job j LEFT JOIN olympus.provider_account a ON a.id=j.account_id";

/// Implements [`JobLedger`] and [`JobInputs`].
pub struct PgJobLedger {
    pool: PgPool,
    clock: SharedClock,
    fixture_only: bool,
    credential_closed: bool,
}

impl PgJobLedger {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self {
            pool,
            clock,
            fixture_only: false,
            credential_closed: false,
        }
    }

    /// Restrict reservations to synthetic fixture account references.
    pub fn fixture_only(mut self) -> Self {
        self.fixture_only = true;
        self
    }

    /// Refuse agent reservations while provider credential isolation is unavailable.
    pub fn credential_closed(mut self) -> Self {
        self.credential_closed = true;
        self
    }
}

fn ledger(error: impl std::error::Error + Send + Sync + 'static) -> JobLedgerError {
    JobLedgerError(Box::new(error))
}

fn decode(row: &PgRow) -> Result<JobRow, sqlx::Error> {
    let state: String = row.try_get("state")?;
    let state = [
        JobState::Reserved,
        JobState::Uncertain,
        JobState::Submitted,
        JobState::Finished,
    ]
    .into_iter()
    .find(|known| known.as_str() == state)
    .ok_or_else(|| sqlx::Error::Decode(format!("unknown Job state {state:?}").into()))?;
    Ok(JobRow {
        attempt_id: AttemptId(row.try_get("attempt_id")?),
        project_id: ProjectId(row.try_get("project_id")?),
        run_id: RunId(row.try_get("run_id")?),
        step_id: StepId(row.try_get("step_id")?),
        job_name: row.try_get("job_name")?,
        operation_key: row.try_get("operation_key")?,
        secret_ref: row.try_get("secret_ref")?,
        image: row.try_get("image")?,
        egress_revision: row.try_get("egress_revision")?,
        state,
        created_at: row.try_get("created_at")?,
    })
}

/// Whether the claim is current and its lease live. Reads without a lock.
async fn claim_is_live(
    conn: &mut PgConnection,
    claim: &ClaimRef,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM olympus.step \
         WHERE id=$1 AND fencing_token=$2 AND status='claimed' AND lease_expires_at>$3)",
    )
    .bind(claim.step_id.as_uuid())
    .bind(claim.fencing_token)
    .bind(now)
    .fetch_one(conn)
    .await
}

fn claim_ref(claim: &Claim) -> ClaimRef {
    ClaimRef {
        step_id: claim.step_id,
        fencing_token: claim.fencing_token,
    }
}

impl PgJobLedger {
    async fn close(
        &self,
        actor: &Actor,
        attempt: AttemptId,
        outcome: &AttemptOutcome,
    ) -> Result<(), StorageError> {
        let now = self.clock.now();
        let mut tx = self.pool.begin().await?;
        // Locked first, so that of two closes only one sees the row open.
        let Some(job) = charge::lock_open(&mut tx, attempt).await? else {
            return Ok(());
        };
        sqlx::query(
            "UPDATE olympus.agent_job SET state='finished',outcome=$2,finished_at=$3,updated_at=$3 \
             WHERE attempt_id=$1",
        )
        .bind(attempt.as_uuid())
        .bind(outcome.label())
        .bind(now)
        .execute(&mut *tx)
        .await?;
        charge::record(&mut tx, attempt, &job, outcome, now).await?;
        let (project, account) = (job.project_id, job.account_id);
        if *outcome == AttemptOutcome::Adapter(AdapterFailure::AuthExpired) {
            let expired = sqlx::query(
                "UPDATE olympus.provider_account SET status='auth_expired',updated_at=$2 \
                 WHERE id=$1 AND status='active'",
            )
            .bind(account)
            .bind(now)
            .execute(&mut *tx)
            .await?
            .rows_affected();
            if expired == 1 {
                let event = NewAudit {
                    project_id: Some(ProjectId(project)),
                    actor: actor.clone(),
                    event_name: "agent.account.auth_expired",
                    payload: json!({
                        "schema_version": 1,
                        "account_id": account,
                        "attempt_id": attempt,
                    }),
                    occurred_at: now,
                };
                audit::append(&mut tx, &event).await?;
            }
        }
        tx.commit().await?;
        Ok(())
    }
}

#[async_trait]
impl JobLedger for PgJobLedger {
    async fn reserve(
        &self,
        actor: &Actor,
        request: &JobRequest<'_>,
        namespace: &str,
    ) -> Result<Reservation, JobLedgerError> {
        if self.credential_closed {
            return Ok(Reservation::Denied(
                olympus_domain::agent_jobs::JobDenied::CredentialIsolationRequired,
            ));
        }
        reserve::reserve(
            &self.pool,
            self.clock.as_ref(),
            actor,
            request,
            namespace,
            self.fixture_only,
        )
        .await
        .map_err(ledger)
    }

    async fn reserve_checks(
        &self,
        actor: &Actor,
        claim: &Claim,
        namespace: &str,
        input: ArtifactId,
    ) -> Result<Reservation, JobLedgerError> {
        let clock = self.clock.as_ref();
        reserve::reserve_checks(&self.pool, clock, actor, claim, namespace, input)
            .await
            .map_err(ledger)
    }

    async fn set_state(&self, attempt: AttemptId, state: JobState) -> Result<bool, JobLedgerError> {
        let changed = sqlx::query(
            "UPDATE olympus.agent_job SET state=$2,updated_at=$3 \
             WHERE attempt_id=$1 AND state<>'finished'",
        )
        .bind(attempt.as_uuid())
        .bind(state.as_str())
        .bind(self.clock.now())
        .execute(&self.pool)
        .await
        .map_err(ledger)?;
        Ok(changed.rows_affected() == 1)
    }

    async fn holds(&self, claim: &ClaimRef) -> Result<bool, JobLedgerError> {
        let mut conn = self.pool.acquire().await.map_err(ledger)?;
        let live = claim_is_live(&mut conn, claim, self.clock.now())
            .await
            .map_err(ledger)?;
        let finished: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM olympus.agent_job j \
             JOIN olympus.attempt a ON a.id=j.attempt_id \
             WHERE a.step_id=$1 AND a.fencing_token=$2 AND j.state='finished')",
        )
        .bind(claim.step_id.as_uuid())
        .bind(claim.fencing_token)
        .fetch_one(&mut *conn)
        .await
        .map_err(ledger)?;
        Ok(live && !finished)
    }

    async fn finish(
        &self,
        actor: &Actor,
        attempt: AttemptId,
        outcome: &AttemptOutcome,
    ) -> Result<(), JobLedgerError> {
        self.close(actor, attempt, outcome).await.map_err(ledger)
    }

    async fn defer(
        &self,
        actor: &Actor,
        claim: &Claim,
        reason: DeferReason,
    ) -> Result<bool, JobLedgerError> {
        defer::defer(&self.pool, self.clock.as_ref(), actor, claim, reason)
            .await
            .map_err(ledger)
    }

    async fn current_grant(&self, project: ProjectId) -> Result<Option<Uuid>, JobLedgerError> {
        sqlx::query_scalar(
            "SELECT id FROM olympus.execution_grant \
             WHERE project_id=$1 AND revoked_at IS NULL AND expires_at>$2 \
             ORDER BY created_at DESC,id DESC LIMIT 1",
        )
        .bind(project.as_uuid())
        .bind(self.clock.now())
        .fetch_optional(&self.pool)
        .await
        .map_err(ledger)
    }

    async fn abandoned(&self) -> Result<Vec<JobRow>, JobLedgerError> {
        sqlx::query(&format!(
            "{SELECT_JOB} JOIN olympus.attempt t ON t.id=j.attempt_id \
             WHERE j.state<>'finished' AND t.status<>'started' ORDER BY j.created_at,j.attempt_id"
        ))
        .fetch_all(&self.pool)
        .await
        .map_err(ledger)?
        .iter()
        .map(|row| decode(row).map_err(ledger))
        .collect()
    }

    async fn unknown_jobs(&self, names: &[String]) -> Result<Vec<String>, JobLedgerError> {
        let closed_without_a_job = [
            AttemptOutcome::Deleted,
            AttemptOutcome::ClusterUnavailable,
            AttemptOutcome::LeaseLost,
            AttemptOutcome::Rejected,
        ]
        .map(|outcome| outcome.label());
        sqlx::query_scalar(
            "SELECT n.name FROM unnest($1::text[]) WITH ORDINALITY AS n(name,at) \
             WHERE NOT EXISTS (SELECT 1 FROM olympus.agent_job j WHERE j.job_name=n.name \
             AND (j.state<>'finished' OR j.outcome<>ALL($2))) ORDER BY n.at",
        )
        .bind(names)
        .bind(closed_without_a_job)
        .fetch_all(&self.pool)
        .await
        .map_err(ledger)
    }

    async fn ended_runs(
        &self,
        runs: &[RunId],
        before: DateTime<Utc>,
    ) -> Result<Vec<RunId>, JobLedgerError> {
        let ids: Vec<Uuid> = runs.iter().map(RunId::as_uuid).collect();
        let ended: Vec<Uuid> = sqlx::query_scalar(
            "SELECT n.id FROM unnest($1::uuid[]) WITH ORDINALITY AS n(id,at) \
             LEFT JOIN olympus.run r ON r.id=n.id \
             WHERE r.id IS NULL OR r.finished_at<=$2 ORDER BY n.at",
        )
        .bind(ids)
        .bind(before)
        .fetch_all(&self.pool)
        .await
        .map_err(ledger)?;
        Ok(ended.into_iter().map(RunId).collect())
    }
}

#[async_trait]
impl JobInputs for PgJobLedger {
    async fn declared(
        &self,
        attempt: AttemptId,
        artifact: ArtifactId,
    ) -> Result<bool, JobLedgerError> {
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM olympus.agent_job \
             WHERE attempt_id=$1 AND $2=ANY(input_artifact_ids))",
        )
        .bind(attempt.as_uuid())
        .bind(artifact.as_uuid())
        .fetch_one(&self.pool)
        .await
        .map_err(ledger)
    }
}
