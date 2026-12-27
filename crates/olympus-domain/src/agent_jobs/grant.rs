//! Whether a role attempt may become a Job.

use std::sync::LazyLock;

use chrono::{DateTime, Utc};
use regex::Regex;

use crate::{
    agent_contract::{TaskEnvelope, validate_envelope},
    ids::{AttemptId, ProjectId, RunId, StepId},
    workflow::roles::Role,
};

/// A Kubernetes Secret holds at most 1 MiB.
pub const MAX_ENVELOPE_BYTES: usize = 900_000;
const MAX_HOST_CHARS: usize = 253;

static HOST_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\.?([a-z0-9]([a-z0-9-]*[a-z0-9])?\.)+[a-z]{2,}$")
        .expect("the host pattern is a valid regex")
});

/// The claimed step, which an envelope must name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobIds {
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub step_id: StepId,
    pub attempt_id: AttemptId,
    pub node_key: String,
    pub iteration: i32,
}

/// Permission of a project to run roles in one namespace for a while.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    pub project_id: ProjectId,
    pub namespace: String,
    pub roles: Vec<Role>,
    pub expires_at: DateTime<Utc>,
    pub revoked_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum JobDenied {
    #[error("the envelope is not valid")]
    EnvelopeInvalid,
    #[error("the envelope belongs to another attempt")]
    EnvelopeMismatch,
    #[error("the envelope is larger than {MAX_ENVELOPE_BYTES} bytes")]
    EnvelopeTooLarge,
    #[error("there is no such grant")]
    MissingGrant,
    #[error("the grant belongs to another project")]
    CrossProject,
    #[error("the grant is for the namespace {granted}, not {requested}")]
    CrossNamespace {
        granted: String,
        requested: String,
    },
    #[error("the grant has expired")]
    GrantExpired,
    #[error("the grant is revoked")]
    GrantRevoked,
    #[error("the grant does not cover the role {}", .0.as_str())]
    RoleNotGranted(Role),
    #[error("the role {} has no egress allowlist", .0.as_str())]
    NoEgressAllowlist(Role),
    #[error("the project has no provider account")]
    NoAccount,
    #[error("provider credential isolation is required")]
    CredentialIsolationRequired,
    #[error("the project names no agent image")]
    NoImage,
}

impl JobDenied {
    pub fn label(&self) -> &'static str {
        match self {
            Self::EnvelopeInvalid => "envelope_invalid",
            Self::EnvelopeMismatch => "envelope_mismatch",
            Self::EnvelopeTooLarge => "envelope_too_large",
            Self::MissingGrant => "missing_grant",
            Self::CrossProject => "cross_project",
            Self::CrossNamespace { .. } => "cross_namespace",
            Self::GrantExpired => "grant_expired",
            Self::GrantRevoked => "grant_revoked",
            Self::RoleNotGranted(_) => "role_not_granted",
            Self::NoEgressAllowlist(_) => "no_egress_allowlist",
            Self::NoAccount => "no_account",
            Self::CredentialIsolationRequired => "credential_isolation_required",
            Self::NoImage => "no_image",
        }
    }
}

/// The first reason to refuse the Job.
pub fn authorize(
    ids: &JobIds,
    env: &TaskEnvelope,
    namespace: &str,
    grant: Option<&Grant>,
    allowlist_revision: Option<i32>,
    now: DateTime<Utc>,
) -> Result<(), JobDenied> {
    let require = |ok: bool, denied: JobDenied| if ok { Ok(()) } else { Err(denied) };
    validate_envelope(env, now).map_err(|_| JobDenied::EnvelopeInvalid)?;
    let named = JobIds {
        project_id: env.project_id,
        run_id: env.run_id,
        step_id: env.step_id,
        attempt_id: env.attempt_id,
        node_key: env.node_key.clone(),
        iteration: env.iteration,
    };
    require(named == *ids, JobDenied::EnvelopeMismatch)?;
    let bytes = serde_json::to_vec(env).map_err(|_| JobDenied::EnvelopeInvalid)?;
    require(
        bytes.len() <= MAX_ENVELOPE_BYTES,
        JobDenied::EnvelopeTooLarge,
    )?;
    let grant = grant.ok_or(JobDenied::MissingGrant)?;
    require(grant.project_id == ids.project_id, JobDenied::CrossProject)?;
    require(
        grant.namespace == namespace,
        JobDenied::CrossNamespace {
            granted: grant.namespace.clone(),
            requested: namespace.to_owned(),
        },
    )?;
    require(grant.expires_at > now, JobDenied::GrantExpired)?;
    require(grant.revoked_at.is_none(), JobDenied::GrantRevoked)?;
    require(
        grant.roles.contains(&env.role),
        JobDenied::RoleNotGranted(env.role),
    )?;
    require(
        allowlist_revision.is_some(),
        JobDenied::NoEgressAllowlist(env.role),
    )
}

/// A lower-case host name with a top-level domain. A leading dot means every subdomain.
pub fn is_allowed_host_pattern(host: &str) -> bool {
    host.len() <= MAX_HOST_CHARS && HOST_PATTERN.is_match(host)
}
