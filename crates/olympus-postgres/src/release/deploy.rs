//! The deploy operation as the executor reads and moves it.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_app::{
    reads::ReadError,
    release::dispatch::{
        DeployOperation, DeployOperations, DispatchRequest, DispatchTarget, DispatchTargets,
    },
};
use olympus_domain::{ids::StepId, tools::SETTLE_AFTER};
use serde_json::json;
use sqlx::Row;
use uuid::Uuid;

use super::approval::{PgReleaseApproval, operation_state, read_error};

#[async_trait]
impl DeployOperations for PgReleaseApproval {
    async fn load(&self, step: StepId) -> Result<Option<DeployOperation>, ReadError> {
        let row = sqlx::query("SELECT o.id, o.state::text AS state, ra.approval_id, ra.target, ra.image_digest, ra.source_sha, ra.expires_at, \
            r.status::text NOT IN ('cancelling', 'cancelled', 'failed') AND (ra.candidate_id IS NULL OR (c.state <> 'superseded' AND c.verification_revision IS NOT DISTINCT FROM ra.verification_revision)) \
            AND NOT EXISTS(SELECT 1 FROM olympus.release_approval_event e WHERE e.approval_id = ra.approval_id AND e.kind = 'revoked') AS live \
            FROM olympus.operation o \
            JOIN olympus.release_approval ra ON ra.project_id = o.project_id AND ra.operation_key = o.operation_key \
            LEFT JOIN olympus.release_candidate c ON c.id = ra.candidate_id \
            JOIN olympus.run r ON r.id = o.run_id \
            WHERE o.step_id = $1 AND o.kind IN ('deploy','rollback')")
            .bind(step.as_uuid())
            .fetch_optional(&self.pool)
            .await
            .map_err(read_error)?;
        let Some(row) = row else { return Ok(None) };
        let expires_at: DateTime<Utc> = row.try_get("expires_at").map_err(read_error)?;
        let live: bool = row.try_get("live").map_err(read_error)?;
        Ok(Some(DeployOperation {
            id: row.try_get("id").map_err(read_error)?,
            state: operation_state(row.try_get("state").map_err(read_error)?)?,
            request: DispatchRequest {
                target: row.try_get("target").map_err(read_error)?,
                image_digest: row.try_get("image_digest").map_err(read_error)?,
                source_sha: row.try_get("source_sha").map_err(read_error)?,
                approval_id: row.try_get("approval_id").map_err(read_error)?,
            },
            claimable: live && self.clock.now() <= expires_at,
        }))
    }

    async fn mark_uncertain(&self, id: Uuid) -> Result<bool, ReadError> {
        let changed = sqlx::query("UPDATE olympus.operation SET state = 'uncertain', updated_at = $2 WHERE id = $1 AND state = 'reserved'")
            .bind(id)
            .bind(self.clock.now())
            .execute(&self.pool)
            .await
            .map_err(read_error)?;
        Ok(changed.rows_affected() == 1)
    }

    async fn claim_resend(&self, id: Uuid) -> Result<bool, ReadError> {
        let now = self.clock.now();
        let changed = sqlx::query("UPDATE olympus.operation SET updated_at = $2 WHERE id = $1 AND state = 'uncertain' AND updated_at <= $3")
            .bind(id)
            .bind(now)
            .bind(now - SETTLE_AFTER)
            .execute(&self.pool)
            .await
            .map_err(read_error)?;
        Ok(changed.rows_affected() == 1)
    }

    async fn mark_dispatched(&self, id: Uuid) -> Result<(), ReadError> {
        sqlx::query("UPDATE olympus.operation SET state = 'dispatched', updated_at = $2 WHERE id = $1 AND state = 'uncertain'")
            .bind(id)
            .bind(self.clock.now())
            .execute(&self.pool)
            .await
            .map_err(read_error)?;
        Ok(())
    }

    async fn mark_failed(&self, id: Uuid, reason: &str) -> Result<(), ReadError> {
        sqlx::query("UPDATE olympus.operation SET state = 'failed', result = $3, updated_at = $2 WHERE id = $1 AND state = 'uncertain'")
            .bind(id)
            .bind(self.clock.now())
            .bind(json!({"reason":reason}))
            .execute(&self.pool)
            .await
            .map_err(read_error)?;
        Ok(())
    }
}

#[async_trait]
impl DispatchTargets for PgReleaseApproval {
    async fn target(&self, approval_id: Uuid) -> Result<Option<DispatchTarget>, ReadError> {
        let row = sqlx::query("SELECT ra.target, ra.image_digest, ra.source_sha, ra.decided_at, t.deploy_repository, t.deploy_workflow \
            FROM olympus.release_approval ra \
            JOIN olympus.release_target t ON t.project_id = ra.project_id AND t.target_id = ra.target \
            WHERE ra.approval_id = $1")
            .bind(approval_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(read_error)?;
        let Some(row) = row else { return Ok(None) };
        Ok(Some(DispatchTarget {
            request: DispatchRequest {
                target: row.try_get("target").map_err(read_error)?,
                image_digest: row.try_get("image_digest").map_err(read_error)?,
                source_sha: row.try_get("source_sha").map_err(read_error)?,
                approval_id,
            },
            repository: row.try_get("deploy_repository").map_err(read_error)?,
            workflow_path: row.try_get("deploy_workflow").map_err(read_error)?,
            decided_at: row.try_get("decided_at").map_err(read_error)?,
        }))
    }
}
