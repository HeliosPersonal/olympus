//! Parking a step that waits for a quota or a login.

use chrono::{DateTime, TimeDelta, Utc};
use olympus_domain::{
    ids::StepId,
    usage::{DEFAULT_QUOTA_WAIT_SECONDS, MAX_PARK_RAISES},
};
use sqlx::PgConnection;

use super::transitions::StepRow;

/// Gives a parked step its attempt back, at most [`MAX_PARK_RAISES`] times for quota and login
/// parks together. Call it before the finding of this park is written.
pub(super) async fn give_attempt_back(
    conn: &mut PgConnection,
    step: StepId,
) -> Result<(), sqlx::Error> {
    let parks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM olympus.finding \
         WHERE step_id=$1 AND kind IN ('quota_parked','auth_expired')",
    )
    .bind(step.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    if parks < MAX_PARK_RAISES {
        sqlx::query("UPDATE olympus.step SET max_attempts=max_attempts+1 WHERE id=$1")
            .bind(step.as_uuid())
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

/// When the retry of a quota park is due. A step whose newest Job ran out of quota stays on
/// that account and waits for it; any other step waits for the first account to come back.
pub(super) async fn due_at(
    conn: &mut PgConnection,
    step: &StepRow,
    now: DateTime<Utc>,
) -> Result<DateTime<Utc>, sqlx::Error> {
    let default = now + TimeDelta::seconds(DEFAULT_QUOTA_WAIT_SECONDS);
    let newest: Option<(Option<String>, String, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT j.outcome,a.status,a.quota_reset_at FROM olympus.agent_job j \
         JOIN olympus.provider_account a ON a.id=j.account_id WHERE j.step_id=$1 \
         ORDER BY j.created_at DESC,j.attempt_id DESC LIMIT 1",
    )
    .bind(step.id.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    if let Some((outcome, status, reset)) = newest
        && outcome.as_deref() == Some("quota_exhausted")
        && status != "disabled"
    {
        return Ok(reset.filter(|reset| *reset > now).unwrap_or(default));
    }
    let earliest: Option<DateTime<Utc>> = sqlx::query_scalar(
        "SELECT min(quota_reset_at) FROM olympus.provider_account \
         WHERE project_id=$1 AND status='active' AND quota_reset_at>$2",
    )
    .bind(step.project_id.as_uuid())
    .bind(now)
    .fetch_one(&mut *conn)
    .await?;
    Ok(earliest.unwrap_or(default))
}
