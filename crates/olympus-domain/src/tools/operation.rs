//! The named operations, who may run them and what each asks of GitHub.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::workflow::roles::Role;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationRole {
    Developer,
    Qa,
    Integration,
}

impl OperationRole {
    /// `None` for a role that holds no operation.
    pub fn from_role(role: Role) -> Option<Self> {
        match role {
            Role::Developer => Some(Self::Developer),
            Role::Qa => Some(Self::Qa),
            Role::Explorer | Role::Analyst | Role::Oracle => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Developer => "developer",
            Self::Qa => "qa",
            Self::Integration => "integration",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationKind {
    GitPush,
    PrOpen,
    PrUpdate,
    CiStart,
}

impl OperationKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::GitPush => "git_push",
            Self::PrOpen => "pr_open",
            Self::PrUpdate => "pr_update",
            Self::CiStart => "ci_start",
        }
    }
}

pub fn role_operations(role: OperationRole) -> &'static [OperationKind] {
    use OperationKind::{CiStart, GitPush, PrOpen, PrUpdate};
    match role {
        OperationRole::Developer | OperationRole::Qa => &[GitPush, PrOpen, PrUpdate],
        OperationRole::Integration => &[GitPush, PrOpen, PrUpdate, CiStart],
    }
}

/// The only environment of a grant.
pub const CI_ENVIRONMENT: &str = "ci";

/// GitHub permission to `read` or `write`.
pub type Permissions = BTreeMap<&'static str, &'static str>;

/// What the installation token of an operation holds, and nothing more.
pub fn required_permissions(kind: OperationKind) -> Permissions {
    let permission = match kind {
        OperationKind::GitPush => "contents",
        OperationKind::PrOpen | OperationKind::PrUpdate => "pull_requests",
        OperationKind::CiStart => "actions",
    };
    Permissions::from([(permission, "write")])
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Operation {
    GitPush {
        head_sha: String,
    },
    PrOpen {
        base: String,
        title: String,
        body: String,
    },
    PrUpdate {
        number: i32,
        title: Option<String>,
        body: Option<String>,
    },
    CiStart {
        workflow: String,
        head_sha: String,
    },
}

impl Operation {
    pub fn kind(&self) -> OperationKind {
        match self {
            Self::GitPush { .. } => OperationKind::GitPush,
            Self::PrOpen { .. } => OperationKind::PrOpen,
            Self::PrUpdate { .. } => OperationKind::PrUpdate,
            Self::CiStart { .. } => OperationKind::CiStart,
        }
    }
}

/// One call of a tool, as it is stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolRequest {
    pub request_id: String,
    pub grant_id: Uuid,
    pub role: OperationRole,
    pub repository: String,
    pub environment: String,
    pub version: String,
    pub worktree: Option<String>,
    pub branch: String,
    pub operation: Operation,
}

/// What a record proves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceClass {
    ToolAcknowledgement,
    IndependentVerification,
    DeploymentEvidence,
}

impl EvidenceClass {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::ToolAcknowledgement => "tool_acknowledgement",
            Self::IndependentVerification => "independent_verification",
            Self::DeploymentEvidence => "deployment_evidence",
        }
    }

    pub fn counts_as_independent_qa(self) -> bool {
        self == Self::IndependentVerification
    }

    pub fn counts_as_deployment(self) -> bool {
        self == Self::DeploymentEvidence
    }
}
