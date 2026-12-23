//! PostgreSQL ledger of tool grants and calls, and the pull request records.

use async_trait::async_trait;
use chrono::{DateTime, TimeDelta, Utc};
use olympus_app::{
    execution::Claim,
    tools::{
        GrantError, ProtectError, Submission, Taken, ToolCall, ToolLedger, ToolLedgerError,
        WriteResult,
    },
};
use olympus_domain::{
    clock::SharedClock,
    domain::actor::Actor,
    ids::ProjectId,
    tools::{OperationRole, ToolDenied, ToolGrant, ToolRequest},
};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::storage::{
    StorageError,
    audit::{self, NewAudit},
};

mod finish;
mod grants;
mod operations;
pub(crate) mod pull_requests;
mod recovery;
mod sends;
mod submit;

pub use pull_requests::PgPullRequests;

/// Implements [`ToolLedger`] on one pool.
pub struct PgToolLedger {
    pool: PgPool,
    clock: SharedClock,
}

impl PgToolLedger {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }
}

fn ledger(error: impl std::error::Error + Send + Sync + 'static) -> ToolLedgerError {
    ToolLedgerError(Box::new(error))
}

/// The claim names a `claimed` step with a live lease and its `started` attempt.
pub(crate) async fn claim_is_live(
    conn: &mut PgConnection,
    claim: &Claim,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM olympus.step s JOIN olympus.attempt a ON a.step_id=s.id \
         WHERE s.id=$1 AND s.run_id=$2 AND s.project_id=$3 AND s.fencing_token=$4 \
         AND s.status='claimed' AND s.lease_expires_at>$5 AND a.id=$6 AND a.status='started')",
    )
    .bind(claim.step_id.as_uuid())
    .bind(claim.run_id.as_uuid())
    .bind(claim.project_id.as_uuid())
    .bind(claim.fencing_token)
    .bind(now)
    .bind(claim.attempt_id.as_uuid())
    .fetch_one(conn)
    .await
}

/// Locks the run and then the step, so that the lease cannot move during the transaction.
pub(crate) async fn lock_claim(conn: &mut PgConnection, claim: &Claim) -> Result<(), sqlx::Error> {
    lock_step(conn, claim.run_id.as_uuid(), claim.step_id.as_uuid()).await
}

/// The locks of `lock_claim` by the ids of the run and the step.
async fn lock_step(conn: &mut PgConnection, run: Uuid, step: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT 1 FROM olympus.run WHERE id=$1 FOR KEY SHARE")
        .bind(run)
        .execute(&mut *conn)
        .await?;
    sqlx::query("SELECT 1 FROM olympus.step WHERE id=$1 FOR UPDATE")
        .bind(step)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

async fn audit_event(
    conn: &mut PgConnection,
    actor: &Actor,
    project: ProjectId,
    event_name: &'static str,
    payload: Value,
    now: DateTime<Utc>,
) -> Result<(), StorageError> {
    let event = NewAudit {
        project_id: Some(project),
        actor: actor.clone(),
        event_name,
        payload,
        occurred_at: now,
    };
    audit::append(conn, &event).await?;
    Ok(())
}

/// The audit event of a denied call. It holds no text of the request.
fn denial(denied: &ToolDenied, request: &ToolRequest, run: Uuid, attempt: Uuid) -> Value {
    json!({
        "schema_version": 1,
        "reason": denied.label(),
        "operation": request.operation.kind().as_str(),
        "role": request.role.as_str(),
        "run_id": run,
        "attempt_id": attempt,
    })
}

#[async_trait]
impl ToolLedger for PgToolLedger {
    async fn issue_grant(
        &self,
        actor: &Actor,
        claim: &Claim,
        role: OperationRole,
        repository: &str,
        ttl: TimeDelta,
    ) -> Result<ToolGrant, GrantError> {
        self.issue(actor, claim, role, repository, ttl).await
    }

    async fn revoke_grant(
        &self,
        actor: &Actor,
        project: ProjectId,
        grant: Uuid,
    ) -> Result<bool, ToolLedgerError> {
        self.revoke(actor, project, grant).await.map_err(ledger)
    }

    async fn protect_path(
        &self,
        actor: &Actor,
        project: ProjectId,
        pattern: &str,
    ) -> Result<bool, ProtectError> {
        self.protect(actor, project, pattern).await
    }

    async fn protected_patterns(&self, project: ProjectId) -> Result<Vec<String>, ToolLedgerError> {
        sqlx::query_scalar(
            "SELECT pattern FROM olympus.project_protected_path WHERE project_id=$1 \
             ORDER BY pattern COLLATE \"C\"",
        )
        .bind(project.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(ledger)
    }

    async fn submit(
        &self,
        actor: &Actor,
        claim: &Claim,
        request: &ToolRequest,
    ) -> Result<Submission, ToolLedgerError> {
        self.accept(actor, claim, request).await.map_err(ledger)
    }

    async fn take_next(&self, actor: &Actor) -> Result<Option<Taken>, ToolLedgerError> {
        self.take(actor).await.map_err(ledger)
    }

    async fn deny(
        &self,
        actor: &Actor,
        call: &ToolCall,
        denied: &ToolDenied,
    ) -> Result<(), ToolLedgerError> {
        self.refuse(actor, call, denied).await.map_err(ledger)
    }

    async fn complete(
        &self,
        actor: &Actor,
        call: &ToolCall,
        result: &WriteResult,
        flagged: &[String],
    ) -> Result<(), ToolLedgerError> {
        self.succeed(actor, call, result, flagged)
            .await
            .map_err(ledger)
    }

    async fn fail(
        &self,
        actor: &Actor,
        call: &ToolCall,
        reason: &'static str,
    ) -> Result<(), ToolLedgerError> {
        self.close_failed(actor, call, reason).await.map_err(ledger)
    }
}
