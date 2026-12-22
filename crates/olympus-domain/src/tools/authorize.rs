//! Whether a tool call may be accepted.

use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{
    is_sha,
    operation::{Operation, OperationKind, OperationRole, ToolRequest},
};
use crate::{
    domain::actor::Actor,
    ids::{AttemptId, ProjectId, RunId},
};

/// What one attempt may do, on one repository, for a while.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolGrant {
    pub id: Uuid,
    pub project_id: ProjectId,
    pub attempt_id: AttemptId,
    pub role: OperationRole,
    pub repository: String,
    pub environments: Vec<String>,
    pub operations: Vec<OperationKind>,
    pub version: String,
    pub expires_at: DateTime<Utc>,
    pub revoked_at: Option<DateTime<Utc>>,
}

/// What the database says about the caller of a tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallFacts<'a> {
    pub actor: &'a Actor,
    pub claim_live: bool,
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub attempt_id: AttemptId,
    pub grant: Option<&'a ToolGrant>,
    /// The branch of the run and role.
    pub branch: Option<&'a str>,
}

/// What the run and role have done so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetFacts {
    pub pushed_head: Option<String>,
    pub pull_request: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolDenied {
    CallerNotAllowed,
    LeaseLost,
    GrantMissing,
    CrossProject,
    CrossAttempt,
    GrantExpired,
    GrantRevoked,
    RoleNotGranted,
    OperationNotPermitted,
    RepositoryNotGranted,
    EnvironmentNotPermitted,
    VersionMismatch,
    WorktreeMismatch,
    BranchNotPermitted,
    InvalidRequest(&'static str),
    RequestIdConflict,
    NothingPushed,
    HeadNotPushed,
    PullRequestExists,
    PullRequestUnknown,
    HeadNotRecorded,
    ProtectedWorkflowChange(Vec<String>),
}

impl ToolDenied {
    /// The reason without any text of the request.
    pub fn label(&self) -> &'static str {
        match self {
            Self::CallerNotAllowed => "caller_not_allowed",
            Self::LeaseLost => "lease_lost",
            Self::GrantMissing => "grant_missing",
            Self::CrossProject => "cross_project",
            Self::CrossAttempt => "cross_attempt",
            Self::GrantExpired => "grant_expired",
            Self::GrantRevoked => "grant_revoked",
            Self::RoleNotGranted => "role_not_granted",
            Self::OperationNotPermitted => "operation_not_permitted",
            Self::RepositoryNotGranted => "repository_not_granted",
            Self::EnvironmentNotPermitted => "environment_not_permitted",
            Self::VersionMismatch => "version_mismatch",
            Self::WorktreeMismatch => "worktree_mismatch",
            Self::BranchNotPermitted => "branch_not_permitted",
            Self::InvalidRequest(_) => "invalid_request",
            Self::RequestIdConflict => "request_id_conflict",
            Self::NothingPushed => "nothing_pushed",
            Self::HeadNotPushed => "head_not_pushed",
            Self::PullRequestExists => "pull_request_exists",
            Self::PullRequestUnknown => "pull_request_unknown",
            Self::HeadNotRecorded => "head_not_recorded",
            Self::ProtectedWorkflowChange(_) => "protected_workflow_change",
        }
    }
}

/// The first check that fails.
pub fn authorize(
    facts: &CallFacts<'_>,
    request: &ToolRequest,
    now: DateTime<Utc>,
) -> Result<(), ToolDenied> {
    use ToolDenied as D;

    if !matches!(facts.actor, Actor::Orchestrator(_)) {
        return Err(D::CallerNotAllowed);
    }
    if !facts.claim_live {
        return Err(D::LeaseLost);
    }
    let grant = facts
        .grant
        .filter(|grant| grant.id == request.grant_id)
        .ok_or(D::GrantMissing)?;
    let worktree = match request.role {
        OperationRole::Developer | OperationRole::Qa => {
            Some(format!("{}-{}", facts.run_id, request.role.as_str()))
        }
        OperationRole::Integration => None,
    };
    let checks = [
        (grant.project_id == facts.project_id, D::CrossProject),
        (grant.attempt_id == facts.attempt_id, D::CrossAttempt),
        (grant.expires_at > now, D::GrantExpired),
        (grant.revoked_at.is_none(), D::GrantRevoked),
        (request.role == grant.role, D::RoleNotGranted),
        (
            grant.operations.contains(&request.operation.kind()),
            D::OperationNotPermitted,
        ),
        (
            request.repository == grant.repository,
            D::RepositoryNotGranted,
        ),
        (
            grant.environments.contains(&request.environment),
            D::EnvironmentNotPermitted,
        ),
        (request.version == grant.version, D::VersionMismatch),
        (request.worktree == worktree, D::WorktreeMismatch),
        (
            facts.branch == Some(request.branch.as_str()),
            D::BranchNotPermitted,
        ),
    ];
    if let Some((_, denied)) = checks.into_iter().find(|(passed, _)| !passed) {
        return Err(denied);
    }
    match invalid_field(request) {
        Some(field) => Err(D::InvalidRequest(field)),
        None => Ok(()),
    }
}

/// Whether the operation fits what the run and role have done.
pub fn check_target(operation: &Operation, facts: &TargetFacts) -> Result<(), ToolDenied> {
    match operation {
        Operation::GitPush { .. } => Ok(()),
        Operation::PrOpen { .. } if facts.pushed_head.is_none() => Err(ToolDenied::NothingPushed),
        Operation::PrOpen { .. } if facts.pull_request.is_some() => {
            Err(ToolDenied::PullRequestExists)
        }
        Operation::PrOpen { .. } => Ok(()),
        Operation::PrUpdate { number, .. } if facts.pull_request != Some(*number) => {
            Err(ToolDenied::PullRequestUnknown)
        }
        Operation::PrUpdate { .. } => Ok(()),
        Operation::CiStart { head_sha, .. } if facts.pushed_head.as_ref() != Some(head_sha) => {
            Err(ToolDenied::HeadNotPushed)
        }
        Operation::CiStart { .. } => Ok(()),
    }
}

/// The first field of the request that has a bad value.
fn invalid_field(request: &ToolRequest) -> Option<&'static str> {
    let id = &request.request_id;
    if !(1..=128).contains(&id.len()) || !only(id, b"._:-") {
        return Some("request_id");
    }
    // `jsonb` cannot store a NUL.
    let title_ok =
        |title: &str| (1..=200).contains(&title.chars().count()) && !title.contains('\0');
    let body_ok = |body: &str| body.chars().count() <= 20_000 && !body.contains('\0');
    let fields: [(&str, bool); 4] = match &request.operation {
        Operation::GitPush { head_sha } => [("head_sha", is_sha(head_sha)), PASS, PASS, PASS],
        Operation::PrOpen { base, title, body } => [
            ("base", is_base(base)),
            ("title", title_ok(title)),
            ("body", body_ok(body)),
            PASS,
        ],
        Operation::PrUpdate {
            number,
            title,
            body,
        } => [
            ("title", title.as_deref().is_none_or(title_ok)),
            ("body", body.as_deref().is_none_or(body_ok)),
            ("number", *number >= 1),
            ("patch", title.is_some() || body.is_some()),
        ],
        Operation::CiStart { workflow, head_sha } => [
            ("head_sha", is_sha(head_sha)),
            ("workflow", is_workflow_file(workflow)),
            PASS,
            PASS,
        ],
    };
    fields
        .into_iter()
        .find(|(_, valid)| !valid)
        .map(|(field, _)| field)
}

const PASS: (&str, bool) = ("", true);

/// ASCII letters, digits and the given marks.
fn only(value: &str, marks: &[u8]) -> bool {
    value
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || marks.contains(&byte))
}

fn is_base(base: &str) -> bool {
    base.len() <= 200
        && base.starts_with(|c: char| c.is_ascii_alphanumeric())
        && only(base, b"._/-")
        && !base.contains("..")
}

fn is_workflow_file(name: &str) -> bool {
    let stem = name
        .strip_suffix(".yml")
        .or_else(|| name.strip_suffix(".yaml"));
    stem.is_some_and(|stem| !stem.is_empty() && only(stem, b"_.-"))
}
