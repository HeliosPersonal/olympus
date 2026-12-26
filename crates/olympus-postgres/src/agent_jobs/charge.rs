//! What the close of a Job row records: the time and share it is charged and the quota wait of
//! its account. Every Job passes here, the reaper's included.

use chrono::{DateTime, TimeDelta, Utc};
use olympus_app::agent_jobs::ports::JobState;
use olympus_domain::{
    agent_contract::AdapterFailure,
    agent_jobs::AttemptOutcome,
    ids::AttemptId,
    usage::{DEFAULT_QUOTA_WAIT_SECONDS, MAX_CHARGED_MS, exhaustion_of, share_usd_micros},
};
use sqlx::{PgConnection, Row};
use uuid::Uuid;

/// An unfinished Job row.
pub(super) struct OpenJob {
    pub project_id: Uuid,
    /// `None` for a check Job.
    pub account_id: Option<Uuid>,
    run_id: Uuid,
    role: String,
    state: String,
    created_at: DateTime<Utc>,
}

/// Locks the row of the attempt. `None` when it is finished or absent.
pub(super) async fn lock_open(
    conn: &mut PgConnection,
    attempt: AttemptId,
) -> Result<Option<OpenJob>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT project_id,account_id,run_id,role,state,created_at FROM olympus.agent_job \
         WHERE attempt_id=$1 AND state<>'finished' FOR UPDATE",
    )
    .bind(attempt.as_uuid())
    .fetch_optional(conn)
    .await?;
    row.map(|row| {
        Ok(OpenJob {
            project_id: row.try_get("project_id")?,
            account_id: row.try_get("account_id")?,
            run_id: row.try_get("run_id")?,
            role: row.try_get("role")?,
            state: row.try_get("state")?,
            created_at: row.try_get("created_at")?,
        })
    })
    .transpose()
}

/// A Job that was never sent, was refused or had no image ran no agent, and a check Job never
/// does.
fn agent_may_have_run(job: &OpenJob, outcome: &AttemptOutcome) -> bool {
    let sent = [JobState::Submitted, JobState::Uncertain]
        .iter()
        .any(|state| state.as_str() == job.state);
    let charged = sent && job.account_id.is_some();
    charged
        && !matches!(
            outcome,
            AttemptOutcome::Rejected | AttemptOutcome::ImagePullFailed
        )
}

pub(super) async fn record(
    conn: &mut PgConnection,
    attempt: AttemptId,
    job: &OpenJob,
    outcome: &AttemptOutcome,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    if agent_may_have_run(job, outcome) {
        let elapsed = u64::try_from((now - job.created_at).num_milliseconds())
            .unwrap_or_default()
            .min(MAX_CHARGED_MS);
        let fee: Option<i64> = sqlx::query_scalar(
            "SELECT monthly_fee_usd_micros FROM olympus.provider_account WHERE id=$1",
        )
        .bind(job.account_id)
        .fetch_one(&mut *conn)
        .await?;
        // The table keeps a fee positive and small, so both conversions hold.
        let share = fee.map(|fee| share_usd_micros(fee.unsigned_abs(), elapsed));
        sqlx::query(
            "INSERT INTO olympus.job_charge (attempt_id,project_id,run_id,role,elapsed_ms,\
             share_usd_micros,exhaustion,recorded_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
        )
        .bind(attempt.as_uuid())
        .bind(job.project_id)
        .bind(job.run_id)
        .bind(&job.role)
        .bind(elapsed.cast_signed())
        .bind(share.map(u64::cast_signed))
        .bind(exhaustion_of(outcome))
        .bind(now)
        .execute(&mut *conn)
        .await?;
    }
    if let AttemptOutcome::Adapter(AdapterFailure::QuotaExhausted { reset_at }) = outcome {
        let until =
            reset_at.unwrap_or_else(|| now + TimeDelta::seconds(DEFAULT_QUOTA_WAIT_SECONDS));
        sqlx::query(
            "UPDATE olympus.provider_account SET quota_reset_at=$2,updated_at=$3 WHERE id=$1",
        )
        .bind(job.account_id)
        .bind(until)
        .bind(now)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}
