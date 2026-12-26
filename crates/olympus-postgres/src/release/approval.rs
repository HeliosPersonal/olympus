//! Binding an `approved` decision to the candidate, and the port of the approval.

use async_trait::async_trait;
use chrono::Duration;
use olympus_app::{
    reads::ReadError,
    release::{
        CandidateView,
        approval::{
            ApprovalError, ApprovalView, ClaimRequest, Claimed, DeployCaller, GuardError,
            ReleaseApproval, ReportOutcome, ReportRequest, RevokeOutcome, RollbackStatement,
            RollbackView, StatementError, StatementOutcome,
        },
    },
};
use olympus_domain::{
    domain::{actor::Actor, status::NodeKind},
    ids::{ProjectId, RunId, SignalId, StepId},
    release::{
        Reason, Verdict,
        approval::{APPROVAL_TTL_SECS, ApprovalDenial, SubjectFacts, check_subject},
    },
    workflow::{
        graph::{EdgeKind, WorkflowGraph},
        operations::OperationState,
    },
};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use super::{
    lock_target, projection,
    rollback::{self, Proposal},
};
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
pub(crate) enum Binding {
    Deploy {
        candidate: Box<CandidateView>,
        revision: String,
        deploy_node: String,
    },
    Rollback {
        proposal: Proposal,
        deploy_node: String,
    },
}

/// The release a production approval node governs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Scope {
    Production,
    Rollback,
}

/// The `deploy` operation that follows the approval node.
fn deploy_node(graph: &WorkflowGraph, node_key: &str) -> Option<String> {
    graph
        .edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Next && e.from == node_key)
        .filter_map(|e| graph.nodes.iter().find(|n| n.key == e.to))
        .find(|n| {
            n.kind == NodeKind::Operation
                && n.config.get("operation").and_then(Value::as_str) == Some("deploy")
        })
        .map(|n| n.key.clone())
}

/// A rollback run has no candidate: its subject is the prepared proposal.
async fn check_rollback(
    conn: &mut PgConnection,
    graph: &WorkflowGraph,
    step: &StepRow,
    payload: &Value,
) -> Result<Binding, SignalError> {
    let denied = |denial| SignalError::Denied(denial);
    let read = rollback::proposal(conn, step.project_id, step.run_id)
        .await?
        .ok_or_else(|| denied(ApprovalDenial::CandidateNotFound))?;
    lock_target(conn, step.project_id, &read.target)
        .await
        .map_err(database)?;
    let proposal = rollback::proposal(conn, step.project_id, step.run_id)
        .await?
        .ok_or_else(|| denied(ApprovalDenial::CandidateNotFound))?;
    let revision = proposal.statement.to_string();
    let verdict = Verdict {
        qualified: !proposal.replaced,
        reasons: if proposal.replaced {
            vec![Reason::TargetChanged]
        } else {
            Vec::new()
        },
    };
    let facts = SubjectFacts {
        target: &proposal.target,
        image_digest: &proposal.to_digest,
        source_sha: &proposal.to_source_sha,
        superseded: false,
        verification_revision: Some(&revision),
        verdict: &verdict,
    };
    let subject = payload.get("subject").unwrap_or(&Value::Null);
    check_subject(subject, &facts).map_err(SignalError::Denied)?;
    let deploy_node = deploy_node(graph, &step.node_key)
        .ok_or_else(|| denied(ApprovalDenial::DeployStepMissing))?;
    Ok(Binding::Rollback {
        proposal,
        deploy_node,
    })
}

/// `None` when the node is not a production approval of a release-governed project.
pub(crate) async fn check(
    conn: &mut PgConnection,
    clock: &dyn Clock,
    graph: &WorkflowGraph,
    step: &StepRow,
    payload: &Value,
) -> Result<Option<Binding>, SignalError> {
    let Some(scope) = approval_scope(graph, &step.node_key) else {
        return Ok(None);
    };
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
    if scope == Scope::Rollback {
        return check_rollback(conn, graph, step, payload).await.map(Some);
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
    let (Some(deploy_node), Some(revision)) = (
        deploy_node(graph, &step.node_key),
        candidate.verification_revision.clone(),
    ) else {
        return denied(ApprovalDenial::DeployStepMissing);
    };
    Ok(Some(Binding::Deploy {
        deploy_node,
        revision,
        candidate: Box::new(candidate),
    }))
}

pub(super) fn approval_scope(graph: &WorkflowGraph, node_key: &str) -> Option<Scope> {
    let node = graph
        .nodes
        .iter()
        .find(|n| n.key == node_key && n.kind == NodeKind::Human)?;
    match node.config.get("approval_scope").and_then(Value::as_str)? {
        "production" => Some(Scope::Production),
        "rollback" => Some(Scope::Rollback),
        _ => None,
    }
}

/// The columns of a release approval that differ between a deploy and a rollback.
struct Bound {
    deploy_node: String,
    action: &'static str,
    candidate_id: Option<Uuid>,
    target: String,
    image_digest: String,
    source_sha: String,
    revision: String,
    target_revision: Option<String>,
}

impl From<Binding> for Bound {
    fn from(binding: Binding) -> Self {
        match binding {
            Binding::Deploy {
                candidate,
                revision,
                deploy_node,
            } => Self {
                deploy_node,
                action: "deploy",
                candidate_id: Some(candidate.id.as_uuid()),
                target: candidate.target,
                image_digest: candidate.image_digest,
                source_sha: candidate.source_sha,
                revision,
                target_revision: candidate.target_revision,
            },
            Binding::Rollback {
                proposal,
                deploy_node,
            } => Self {
                deploy_node,
                action: "rollback",
                candidate_id: None,
                target: proposal.target,
                image_digest: proposal.to_digest,
                source_sha: proposal.to_source_sha,
                revision: proposal.statement.to_string(),
                target_revision: Some(proposal.from_digest),
            },
        }
    }
}

/// Writes the release approval and reserves its operation, in the decision's transaction.
pub(crate) async fn bind(
    conn: &mut PgConnection,
    clock: &dyn Clock,
    step: &StepRow,
    signal: SignalId,
    binding: Binding,
) -> Result<(), SignalError> {
    let binding = Bound::from(binding);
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
    let request = json!({"approval_id":approval_id,"target":binding.target,
        "image_digest":binding.image_digest,"source_sha":binding.source_sha,
        "verification_revision":binding.revision,"target_revision":binding.target_revision});
    let operation = operations::reserve(conn, clock, &deploy, "deploy", request)
        .await
        .map_err(database)?;
    let now = clock.now();
    sqlx::query("INSERT INTO olympus.release_approval (approval_id, project_id, run_id, candidate_id, target, image_digest, source_sha, verification_revision, target_revision, operation_key, decided_at, expires_at, action) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)")
        .bind(approval_id)
        .bind(step.project_id.as_uuid())
        .bind(step.run_id.as_uuid())
        .bind(binding.candidate_id)
        .bind(&binding.target)
        .bind(&binding.image_digest)
        .bind(&binding.source_sha)
        .bind(&binding.revision)
        .bind(&binding.target_revision)
        .bind(&operation.operation_key)
        .bind(now)
        .bind(now + Duration::seconds(APPROVAL_TTL_SECS))
        .bind(binding.action)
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

    async fn record_statement(
        &self,
        actor: &Actor,
        project: ProjectId,
        target: &str,
        statement: RollbackStatement,
    ) -> Result<StatementOutcome, StatementError> {
        self.store_statement(actor, project, target, statement)
            .await
    }

    async fn rollback_status(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<Option<RollbackView>>, ReadError> {
        self.read_rollback(project, run).await
    }
}
