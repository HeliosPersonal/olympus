//! Putting a claimed step back without using up an attempt.

use chrono::Duration;
use olympus_app::{agent_jobs::ports::DeferReason, execution::Claim};
use olympus_domain::{clock::Clock, domain::actor::Actor};
use serde_json::json;
use sqlx::PgPool;

use super::{claim_is_live, claim_ref};
use crate::storage::{
    StorageError,
    history::{self, NewHistory},
};

const DELAY: Duration = Duration::seconds(60);

/// Returns false and changes nothing when the claim is not current or the run is ending. The
/// row of the attempt may be finished already, so it is not looked at.
pub(super) async fn defer(
    pool: &PgPool,
    clock: &dyn Clock,
    actor: &Actor,
    claim: &Claim,
    reason: DeferReason,
) -> Result<bool, StorageError> {
    let mut tx = pool.begin().await?;
    let run: Option<String> =
        sqlx::query_scalar("SELECT status::text FROM olympus.run WHERE id=$1 FOR UPDATE")
            .bind(claim.run_id.as_uuid())
            .fetch_optional(&mut *tx)
            .await?;
    sqlx::query("SELECT 1 FROM olympus.step WHERE id=$1 FOR UPDATE")
        .bind(claim.step_id.as_uuid())
        .execute(&mut *tx)
        .await?;
    let now = clock.now();
    let resumable = matches!(run.as_deref(), Some("running" | "blocked"));
    if !resumable || !claim_is_live(&mut tx, &claim_ref(claim), now).await? {
        return Ok(false);
    }
    sqlx::query(
        "UPDATE olympus.step SET status='ready',available_at=$2,lease_owner=NULL,\
         lease_expires_at=NULL,max_attempts=max_attempts+1,updated_at=$3 WHERE id=$1",
    )
    .bind(claim.step_id.as_uuid())
    .bind(now + DELAY)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE olympus.attempt SET status='abandoned',finished_at=$2 \
         WHERE id=$1 AND status='started'",
    )
    .bind(claim.attempt_id.as_uuid())
    .bind(now)
    .execute(&mut *tx)
    .await?;
    let event = NewHistory {
        project_id: claim.project_id,
        run_id: claim.run_id,
        step_id: Some(claim.step_id),
        attempt_id: Some(claim.attempt_id),
        event_name: "workflow.step.deferred",
        from_status: Some("claimed".to_owned()),
        to_status: Some("ready".to_owned()),
        cause: Some(reason.as_str().to_owned()),
        actor: actor.clone(),
        payload: json!({"schema_version": 1, "delay_ms": DELAY.num_milliseconds()}),
        occurred_at: now,
    };
    history::append(&mut tx, &event).await?;
    tx.commit().await?;
    Ok(true)
}
