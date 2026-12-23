//! Parking a step whose subscription quota is used up.

use chrono::{DateTime, TimeDelta, Utc};
use olympus_domain::usage::{DEFAULT_QUOTA_WAIT_SECONDS, MAX_PARK_RAISES};
use sqlx::PgConnection;
use uuid::Uuid;

use super::transitions::StepRow;

/// The account and outcome of the step's newest Job.
type NewestJob = (Option<String>, String, Option<DateTime<Utc>>);

/// Gives the step its attempt back and returns when its retry is due. Call it before the
/// `quota_parked` finding of this park is written.
pub(super) async fn park(
    conn: &mut PgConnection,
    step: &StepRow,
    now: DateTime<Utc>,
) -> Result<DateTime<Utc>, sqlx::Error> {
    let parks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM olympus.finding WHERE step_id=$1 AND kind='quota_parked'",
    )
    .bind(step.id.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    if parks < MAX_PARK_RAISES {
        sqlx::query("UPDATE olympus.step SET max_attempts=max_attempts+1 WHERE id=$1")
            .bind(step.id.as_uuid())
            .execute(&mut *conn)
            .await?;
    }
    due_at(conn, step.id.as_uuid(), step.project_id.as_uuid(), now).await
}

async fn due_at(
    conn: &mut PgConnection,
    step: Uuid,
    project: Uuid,
    now: DateTime<Utc>,
) -> Result<DateTime<Utc>, sqlx::Error> {
    let default = now + TimeDelta::seconds(DEFAULT_QUOTA_WAIT_SECONDS);
    let newest: Option<NewestJob> = sqlx::query_as(
        "SELECT j.outcome,a.status,a.quota_reset_at FROM olympus.agent_job j \
         JOIN olympus.provider_account a ON a.id=j.account_id WHERE j.step_id=$1 \
         ORDER BY j.created_at DESC,j.attempt_id DESC LIMIT 1",
    )
    .bind(step)
    .fetch_optional(&mut *conn)
    .await?;
    if let Some((outcome, status, reset)) = newest
        && status != "disabled"
    {
        if let Some(reset) = reset.filter(|reset| *reset > now) {
            return Ok(reset);
        }
        if outcome.as_deref() == Some("quota_exhausted") {
            return Ok(default);
        }
    }
    let earliest: Option<DateTime<Utc>> = sqlx::query_scalar(
        "SELECT min(quota_reset_at) FROM olympus.provider_account \
         WHERE project_id=$1 AND status='active' AND quota_reset_at>$2",
    )
    .bind(project)
    .bind(now)
    .fetch_one(&mut *conn)
    .await?;
    Ok(earliest.unwrap_or(default))
}
