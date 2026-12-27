//! Verification of an exact Developer and QA commit pair.

use std::{sync::Arc, time::Duration};

use olympus_domain::{
    clock::SharedClock,
    evidence::ReportError,
    redact::Redactor,
    workflow::{
        roles::Role,
        scope::{ScopeRules, ScopeViolation},
    },
};

use crate::{
    artifacts::{ArtifactCatalog, ArtifactError, store::ArtifactStore},
    execution::AdapterError,
    tools::ToolLedger,
    worktrees::{
        ports::{BranchLedgerError, RoleBranches, WorktreeGitError, WorktreeRepository},
        roles::RoleWorktrees,
    },
};

mod findings;
pub mod ports;
mod publish;
mod report;
mod status;
mod verify;

pub use publish::{Publication, PublishError};
pub use status::{CurrentVerdictError, ReadVerdictError, VerdictReader};

use ports::{CheckRunner, CheckRunnerError, CompositionRepository, VerificationLedger};

/// Longer than a lease, so the caller renews the lease of its claim during a verification.
const CHECK_LIMIT: Duration = Duration::from_secs(3600);

#[derive(Clone)]
pub struct VerificationPorts {
    pub ledger: Arc<dyn VerificationLedger>,
    pub roles: Arc<dyn RoleBranches>,
    pub worktrees: Arc<RoleWorktrees>,
    pub git: Arc<dyn WorktreeRepository>,
    pub composition: Arc<dyn CompositionRepository>,
    pub catalog: Arc<dyn ArtifactCatalog>,
    pub store: Arc<dyn ArtifactStore>,
    pub runner: Arc<dyn CheckRunner>,
    pub tools: Arc<dyn ToolLedger>,
}

/// Composes the recorded heads of a run, checks the commit and keeps the verdict.
pub struct VerificationService {
    ports: VerificationPorts,
    rules: ScopeRules,
    redactor: Redactor,
    clock: SharedClock,
    check_limit: Duration,
    reader: VerdictReader,
}

impl VerificationService {
    pub fn new(
        ports: VerificationPorts,
        rules: ScopeRules,
        redactor: Redactor,
        clock: SharedClock,
    ) -> Self {
        let reader = VerdictReader::new(
            ports.ledger.clone(),
            ports.roles.clone(),
            ports.composition.clone(),
        );
        Self {
            reader,
            ports,
            rules,
            redactor,
            clock,
            check_limit: CHECK_LIMIT,
        }
    }

    pub fn with_check_limit(mut self, limit: Duration) -> Self {
        self.check_limit = limit;
        self
    }

    pub fn reader(&self) -> &VerdictReader {
        &self.reader
    }
}

#[derive(Debug, thiserror::Error)]
pub enum VerifyError {
    #[error("the run does not exist")]
    RunNotFound,
    #[error("the work was not done under the current criteria")]
    StaleCriteria { current_revision: Option<i32> },
    #[error("the {} has no contribution", .0.as_str())]
    MissingContribution(Role),
    #[error("the {} branch does not start at the source revision of the run", .0.as_str())]
    BaseMismatch(Role),
    #[error("the mirror does not have the {} head", .0.as_str())]
    UnknownCommit(Role),
    #[error("the {} head does not descend from its base", .0.as_str())]
    NotDescendant(Role),
    #[error("the {} head is over the limits", .0.as_str())]
    TooLarge(Role),
    #[error("the {} changed paths outside its scope: {:?}", .0.as_str(), .1)]
    ScopeViolation(Role, Vec<ScopeViolation>),
    #[error("the composed commit of a stored verdict cannot be made again")]
    ComposedLost,
    #[error("the two heads conflict: {0:?}")]
    MergeConflict(Vec<String>),
    #[error("the composed tree changes the checks of QA: {0:?}")]
    QaTampering(Vec<String>),
    #[error("the context pack is {0}")]
    ContextPack(&'static str),
    #[error(transparent)]
    Runner(CheckRunnerError),
    #[error("bad runner report: {0}")]
    BadReport(ReportError),
    #[error("another verdict of the run was stored first")]
    Raced,
    #[error("the claim is no longer live")]
    LeaseLost,
    #[error(transparent)]
    Git(WorktreeGitError),
    #[error(transparent)]
    Roles(BranchLedgerError),
    #[error(transparent)]
    Artifact(ArtifactError),
    #[error("verification ledger: {0}")]
    Ledger(AdapterError),
}
