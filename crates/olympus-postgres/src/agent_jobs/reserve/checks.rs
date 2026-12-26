//! Reserving the Job row of a check Job, which holds no provider account.

use olympus_app::{agent_jobs::ports::Reservation, execution::Claim};
use olympus_domain::{
    agent_jobs::JobDenied, clock::Clock, domain::actor::Actor, ids::ArtifactId,
    workflow::roles::Role,
};
use sqlx::PgPool;
use uuid::Uuid;

use super::{
    Holding, Opened, allowlist_revision, deny, insert, new_row, open, project_image, unfinished,
};
use crate::storage::StorageError;

const ROLE: &str = "checks";

/// Needs a current grant of the project for the namespace, whatever its roles, and the egress
/// allowlist of `qa`, whose Job reaches the same package hosts.
pub(in super::super) async fn reserve_checks(
    pool: &PgPool,
    clock: &dyn Clock,
    actor: &Actor,
    claim: &Claim,
    namespace: &str,
    input: ArtifactId,
) -> Result<Reservation, StorageError> {
    let Some(Opened { mut tx, now, own }) = open(pool, clock, claim).await? else {
        return Ok(Reservation::LeaseLost);
    };
    let grant: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM olympus.execution_grant \
         WHERE project_id=$1 AND namespace=$2 AND revoked_at IS NULL AND expires_at>$3 \
         ORDER BY created_at DESC,id DESC LIMIT 1",
    )
    .bind(claim.project_id.as_uuid())
    .bind(namespace)
    .bind(now)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(grant) = grant else {
        return deny(tx, actor, claim, ROLE, JobDenied::MissingGrant, now).await;
    };
    let Some(revision) = allowlist_revision(&mut tx, claim.project_id, Role::Qa).await? else {
        let denied = JobDenied::NoEgressAllowlist(Role::Qa);
        return deny(tx, actor, claim, ROLE, denied, now).await;
    };
    if let Some(own) = own {
        return Ok(Reservation::Held(own));
    }
    if let Some(previous) = unfinished(&mut tx, claim.step_id).await? {
        return Ok(Reservation::Previous(previous));
    }
    let Some(image) = project_image(&mut tx, claim.project_id).await? else {
        return deny(tx, actor, claim, ROLE, JobDenied::NoImage, now).await;
    };
    let row = new_row(claim, Some(image), revision, now);
    let holding = Holding {
        account: None,
        grant,
        role: ROLE,
        namespace,
        inputs: vec![input.as_uuid()],
    };
    insert(&mut tx, &row, holding).await?;
    tx.commit().await?;
    Ok(Reservation::Held(row))
}
