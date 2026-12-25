//! Binding an `approved` decision to the candidate, and the port of the approval.

use async_trait::async_trait;
use chrono::Duration;
use olympus_app::{
    reads::ReadError,
    release::{
        CandidateView,
        approval::{
            ApprovalError, ApprovalView, ClaimRequest, Claimed, DeployCaller, GuardError,
            ReleaseApproval, ReportOutcome, ReportRequest, RevokeOutcome,
        },
    },
};
use olympus_domain::{
    domain::{actor::Actor, status::NodeKind},
    ids::{ProjectId, RunId, SignalId, StepId},
    release::approval::{APPROVAL_TTL_SECS, ApprovalDenial, SubjectFacts, check_subject},
    workflow::{
        graph::{EdgeKind, WorkflowGraph},
        operations::OperationState,
    },
};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use super::{lock_target, projection};
use crate::{
    clock::{Clock, SharedClock},
    workflow::{
        operations,
        signals::{SignalError, step_row},
        transitions::StepRow,
    },
};

/// Implements [`ReleaseApproval`] and the deploy operations on one pool.
pub struct PgReleaseApproval {
    pub(super) pool: PgPool,
    pub(super) clock: SharedClock,
}

impl PgReleaseApproval {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }
}

pub(super) fn read_error<E: std::error::Error + Send + Sync + 'static>(error: E) -> ReadError {
    ReadError::new(error)
}

fn database<E: std::error::Error + Send + Sync + 'static>(error: E) -> SignalError {
    SignalError::Database(sqlx::Error::Decode(Box::new(error)))
}

/// Locks every target of the run's candidates, in one order, and returns whether it has any.
async fn lock_run_targets(
    conn: &mut PgConnection,
    project: ProjectId,
    run: RunId,
) -> Result<bool, SignalError> {
    let targets: Vec<String> = sqlx::query_scalar("SELECT DISTINCT t.target_id FROM olympus.release_candidate c JOIN olympus.release_target t ON t.id = c.target_id WHERE c.project_id = $1 AND c.run_id = $2 ORDER BY t.target_id")
        .bind(project.as_uuid())
        .bind(run.as_uuid())
        .fetch_all(&mut *conn)
        .await?;
    for target in &targets {
        lock_target(conn, project, target).await.map_err(database)?;
    }
    Ok(!targets.is_empty())
}

pub(super) async fn newest_candidate(
    conn: &mut PgConnection,
    project: ProjectId,
    run: RunId,
    clock: &dyn Clock,
) -> Result<Option<CandidateView>, olympus_app::release::EvidenceError> {
    let stored = projection::read(conn, project, Some(run), None, 1).await?;
    Ok(projection::judge(&stored, clock.now())?.pop())
}

/// An approval that passed the checks and is written after the step is settled.
pub(crate) struct Binding {
    candidate: CandidateView,
    revision: String,
    deploy_node: String,
}

/// `None` when the node is not a production approval of a release-governed project.
pub(crate) async fn check(
    conn: &mut PgConnection,
    clock: &dyn Clock,
    graph: &WorkflowGraph,
    step: &StepRow,
    payload: &Value,
) -> Result<Option<Binding>, SignalError> {
    if !is_production_approval(graph, &step.node_key) {
        return Ok(None);
    }
    let governed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM olympus.release_target WHERE project_id = $1)",
    )
    .bind(step.project_id.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    if !governed {
        return Ok(None);
    }
    let denied = |denial| Err(SignalError::Denied(denial));
    if step.status != crate::domain::status::StepStatus::Waiting {
        return denied(ApprovalDenial::NotWaiting);
    }
    if !lock_run_targets(conn, step.project_id, step.run_id).await? {
        return denied(ApprovalDenial::CandidateNotFound);
    }
    let Some(candidate) = newest_candidate(conn, step.project_id, step.run_id, clock)
        .await
        .map_err(database)?
    else {
        return denied(ApprovalDenial::CandidateNotFound);
    };
    let subject = payload.get("subject").unwrap_or(&Value::Null);
    let facts = SubjectFacts {
        target: &candidate.target,
        image_digest: &candidate.image_digest,
        source_sha: &candidate.source_sha,
        superseded: candidate.state == "superseded",
        verification_revision: candidate.verification_revision.as_deref(),
        verdict: &candidate.verdict,
    };
    check_subject(subject, &facts).map_err(SignalError::Denied)?;
    let deploy_node = graph
        .edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Next && e.from == step.node_key)
        .filter_map(|e| graph.nodes.iter().find(|n| n.key == e.to))
        .find(|n| {
            n.kind == NodeKind::Operation
                && n.config.get("operation").and_then(Value::as_str) == Some("deploy")
        });
    let (Some(deploy_node), Some(revision)) =
        (deploy_node, candidate.verification_revision.clone())
    else {
        return denied(ApprovalDenial::DeployStepMissing);
    };
    Ok(Some(Binding {
        deploy_node: deploy_node.key.clone(),
        revision,
        candidate,
    }))
}

pub(super) fn is_production_approval(graph: &WorkflowGraph, node_key: &str) -> bool {
    graph.nodes.iter().any(|n| {
        n.key == node_key
            && n.kind == NodeKind::Human
            && n.config.get("approval_scope").and_then(Value::as_str) == Some("production")
    })
}

/// Writes the release approval and reserves its operation, in the decision's transaction.
pub(crate) async fn bind(
    conn: &mut PgConnection,
    clock: &dyn Clock,
    step: &StepRow,
    signal: SignalId,
    binding: Binding,
) -> Result<(), SignalError> {
    let approval_id: Uuid =
        sqlx::query_scalar("SELECT id FROM olympus.approval WHERE signal_id = $1")
            .bind(signal.as_uuid())
            .fetch_one(&mut *conn)
            .await?;
    let deploy: Uuid = sqlx::query_scalar("SELECT id FROM olympus.step WHERE run_id = $1 AND node_key = $2 ORDER BY iteration DESC LIMIT 1")
        .bind(step.run_id.as_uuid())
        .bind(&binding.deploy_node)
        .fetch_one(&mut *conn)
        .await?;
    let deploy = step_row(conn, StepId::from_uuid(deploy)).await?;
    let candidate = &binding.candidate;
    let request = json!({"approval_id":approval_id,"target":candidate.target,
        "image_digest":candidate.image_digest,"source_sha":candidate.source_sha,
        "verification_revision":binding.revision,"target_revision":candidate.target_revision});
    let operation = operations::reserve(conn, clock, &deploy, "deploy", request)
        .await
        .map_err(database)?;
    let now = clock.now();
    sqlx::query("INSERT INTO olympus.release_approval (approval_id, project_id, run_id, candidate_id, target, image_digest, source_sha, verification_revision, target_revision, operation_key, decided_at, expires_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)")
        .bind(approval_id)
        .bind(step.project_id.as_uuid())
        .bind(step.run_id.as_uuid())
        .bind(candidate.id.as_uuid())
        .bind(&candidate.target)
        .bind(&candidate.image_digest)
        .bind(&candidate.source_sha)
        .bind(&binding.revision)
        .bind(&candidate.target_revision)
        .bind(&operation.operation_key)
        .bind(now)
        .bind(now + Duration::seconds(APPROVAL_TTL_SECS))
        .execute(conn)
        .await?;
    Ok(())
}

pub(super) fn operation_state(text: String) -> Result<OperationState, ReadError> {
    serde_json::from_value(text.into()).map_err(read_error)
}

#[async_trait]
impl ReleaseApproval for PgReleaseApproval {
    async fn view(
        &self,
        project: ProjectId,
        run: RunId,
        node_key: &str,
    ) -> Result<ApprovalView, ApprovalError> {
        self.read_view(project, run, node_key).await
    }

    async fn revoke(
        &self,
        actor: &Actor,
        project: ProjectId,
        run: RunId,
        node_key: &str,
        reason: &str,
    ) -> Result<RevokeOutcome, ApprovalError> {
        self.record_revocation(actor, project, run, node_key, reason)
            .await
    }

    async fn claim(
        &self,
        caller: &DeployCaller,
        request: ClaimRequest,
    ) -> Result<Claimed, GuardError> {
        self.claim_approval(caller, request).await
    }

    async fn report(
        &self,
        caller: &DeployCaller,
        report: ReportRequest,
    ) -> Result<ReportOutcome, GuardError> {
        self.record_report(caller, report).await
    }
}
