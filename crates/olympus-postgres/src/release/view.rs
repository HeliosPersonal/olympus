//! The approval page view and the revocation of a release approval.

use chrono::{DateTime, Utc};
use olympus_app::release::approval::{
    ApprovalError, ApprovalView, OperationView, RevokeOutcome, SubjectView,
};
use olympus_domain::{
    domain::actor::Actor,
    ids::{ProjectId, RunId, StepId},
    release::approval::{BoundFacts, UnboundFacts, bound_state, unbound_state},
    workflow::graph::WorkflowGraph,
};
use serde_json::{Value, json};
use sqlx::{PgConnection, Row, postgres::PgRow};
use uuid::Uuid;

use super::{
    approval::{
        PgReleaseApproval, is_production_approval, newest_candidate, operation_state, read_error,
    },
    lock_run, lock_target,
};
use crate::{
    ids::new_id,
    storage::history::{self, NewHistory},
};

/// The newest step of a production approval node of the run.
async fn approval_step(
    conn: &mut PgConnection,
    project: ProjectId,
    run: RunId,
    node_key: &str,
) -> Result<(Uuid, String), ApprovalError> {
    let graph: Value = sqlx::query_scalar("SELECT w.graph FROM olympus.run r JOIN olympus.workflow_revision w ON w.id = r.workflow_revision_id WHERE r.id = $1 AND r.project_id = $2")
        .bind(run.as_uuid())
        .bind(project.as_uuid())
        .fetch_optional(&mut *conn)
        .await
        .map_err(read_error)?
        .ok_or(ApprovalError::RunNotFound)?;
    let graph: WorkflowGraph = serde_json::from_value(graph).map_err(read_error)?;
    if !is_production_approval(&graph, node_key) {
        return Err(ApprovalError::ApprovalNotFound);
    }
    let step = sqlx::query_as("SELECT id, status::text FROM olympus.step WHERE run_id = $1 AND node_key = $2 ORDER BY iteration DESC LIMIT 1")
        .bind(run.as_uuid())
        .bind(node_key)
        .fetch_optional(conn)
        .await
        .map_err(read_error)?
        .ok_or(ApprovalError::ApprovalNotFound)?;
    Ok(step)
}

/// The release approval of an approval step, with what happened to it.
async fn release_of(conn: &mut PgConnection, step: Uuid) -> Result<Option<PgRow>, sqlx::Error> {
    sqlx::query("SELECT ra.approval_id, ra.target, ra.image_digest, ra.source_sha, ra.verification_revision, ra.operation_key, ra.expires_at, o.state::text AS operation_state, s.status::text AS deploy_status, \
        c.state <> 'superseded' AND c.verification_revision IS NOT DISTINCT FROM ra.verification_revision AS candidate_current, \
        EXISTS(SELECT 1 FROM olympus.release_approval_event e WHERE e.approval_id = ra.approval_id AND e.kind = 'revoked') AS revoked, \
        EXISTS(SELECT 1 FROM olympus.release_approval_event e WHERE e.approval_id = ra.approval_id AND e.kind = 'consumed') AS consumed \
        FROM olympus.release_approval ra JOIN olympus.approval a ON a.id = ra.approval_id \
        JOIN olympus.release_candidate c ON c.id = ra.candidate_id \
        JOIN olympus.operation o ON o.project_id = ra.project_id AND o.operation_key = ra.operation_key \
        JOIN olympus.step s ON s.id = o.step_id WHERE a.step_id = $1")
        .bind(step)
        .fetch_optional(conn)
        .await
}

impl PgReleaseApproval {
    pub(super) async fn read_view(
        &self,
        project: ProjectId,
        run: RunId,
        node_key: &str,
    ) -> Result<ApprovalView, ApprovalError> {
        let mut tx = self.pool.begin().await.map_err(read_error)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *tx)
            .await
            .map_err(read_error)?;
        let (step, status) = approval_step(&mut tx, project, run, node_key).await?;
        let approval: Option<(String, String, DateTime<Utc>)> = sqlx::query_as("SELECT decision::text, decided_by, decided_at FROM olympus.approval WHERE step_id = $1 ORDER BY decided_at DESC LIMIT 1")
            .bind(step)
            .fetch_optional(&mut *tx)
            .await
            .map_err(read_error)?;
        let release = release_of(&mut tx, step).await.map_err(read_error)?;
        let candidate = newest_candidate(&mut tx, project, run, self.clock.as_ref())
            .await
            .map_err(read_error)?;
        let rejected = approval.as_ref().is_some_and(|a| a.0 == "rejected");
        let unbound = UnboundFacts {
            rejected,
            superseded: candidate.as_ref().is_some_and(|c| c.state == "superseded"),
            qualified: candidate.as_ref().is_some_and(|c| c.verdict.qualified),
            decided: approval.is_some(),
            waiting: status == "waiting",
        };
        let mut view = ApprovalView {
            node_key: node_key.to_owned(),
            state: unbound_state(unbound),
            subject: candidate.as_ref().and_then(|c| {
                Some(SubjectView {
                    target: c.target.clone(),
                    image_digest: c.image_digest.clone(),
                    source_sha: c.source_sha.clone(),
                    verification_revision: c.verification_revision.clone()?,
                })
            }),
            verdict: candidate.map(|c| c.verdict),
            approval_id: None,
            decided_by: approval.as_ref().map(|a| a.1.clone()),
            decided_at: approval.map(|a| a.2),
            expires_at: None,
            operation: None,
        };
        if let Some(row) = release {
            self.bound(&mut view, &row).map_err(read_error)?;
        }
        Ok(view)
    }

    /// Replaces the parts of the view that the release approval decides.
    fn bound(&self, view: &mut ApprovalView, row: &PgRow) -> Result<(), sqlx::Error> {
        let expires_at: DateTime<Utc> = row.try_get("expires_at")?;
        let operation = operation_state(row.try_get("operation_state")?)
            .map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
        let deploy_status: String = row.try_get("deploy_status")?;
        view.state = bound_state(BoundFacts {
            operation,
            revoked: row.try_get("revoked")?,
            step_failed: matches!(deploy_status.as_str(), "failed" | "cancelled"),
            expired: self.clock.now() > expires_at,
            candidate_current: row.try_get("candidate_current")?,
        });
        view.subject = Some(SubjectView {
            target: row.try_get("target")?,
            image_digest: row.try_get("image_digest")?,
            source_sha: row.try_get("source_sha")?,
            verification_revision: row.try_get("verification_revision")?,
        });
        view.approval_id = Some(row.try_get("approval_id")?);
        view.expires_at = Some(expires_at);
        view.operation = Some(OperationView {
            key: row.try_get("operation_key")?,
            state: operation,
        });
        Ok(())
    }

    pub(super) async fn record_revocation(
        &self,
        actor: &Actor,
        project: ProjectId,
        run: RunId,
        node_key: &str,
        reason: &str,
    ) -> Result<RevokeOutcome, ApprovalError> {
        let mut tx = self.pool.begin().await.map_err(read_error)?;
        let (step, _) = approval_step(&mut tx, project, run, node_key).await?;
        let target: String = release_of(&mut tx, step)
            .await
            .map_err(read_error)?
            .ok_or(ApprovalError::ApprovalNotFound)?
            .try_get("target")
            .map_err(read_error)?;
        // The run before the target, as every writer does.
        lock_run(&mut tx, project, run).await.map_err(read_error)?;
        lock_target(&mut tx, project, &target)
            .await
            .map_err(read_error)?;
        let row = release_of(&mut tx, step)
            .await
            .map_err(read_error)?
            .ok_or(ApprovalError::ApprovalNotFound)?;
        if row.try_get("revoked").map_err(read_error)? {
            return Ok(RevokeOutcome::Duplicate);
        }
        if row.try_get("consumed").map_err(read_error)? {
            return Err(ApprovalError::AlreadyConsumed);
        }
        let now = self.clock.now();
        sqlx::query("INSERT INTO olympus.release_approval_event (id, project_id, approval_id, kind, reason, actor, recorded_at) VALUES ($1,$2,$3,'revoked',$4,$5,$6)")
            .bind(new_id())
            .bind(project.as_uuid())
            .bind(row.try_get::<Uuid, _>("approval_id").map_err(read_error)?)
            .bind(reason)
            .bind(actor.as_history_string())
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(read_error)?;
        history::append(
            &mut tx,
            &NewHistory {
                project_id: project,
                run_id: run,
                step_id: Some(StepId::from_uuid(step)),
                attempt_id: None,
                event_name: "release.approval.revoked",
                from_status: None,
                to_status: None,
                cause: None,
                actor: actor.clone(),
                payload: json!({"schema_version":1}),
                occurred_at: now,
            },
        )
        .await
        .map_err(read_error)?;
        tx.commit().await.map_err(read_error)?;
        Ok(RevokeOutcome::Revoked)
    }
}
