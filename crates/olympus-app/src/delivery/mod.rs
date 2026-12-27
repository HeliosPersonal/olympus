//! Delivery of a task by agents, from the analysis to the checked commit.

use std::{sync::Arc, time::Duration};

use olympus_domain::{clock::SharedClock, redact::Redactor};

use crate::{
    agent::ports::AttemptRecords,
    agent_jobs::{JobRunner, ports::JobLedger},
    artifacts::{ArtifactCatalog, store::ArtifactStore},
    profiles::RoleProfiles,
    tools::{GithubApi, ToolExecutor, ToolLedger},
    usage::UsageLedger,
    verification::VerificationService,
    workflow::{attempt_pin::AttemptInputs, ledger::BriefLedger},
    worktrees::roles::RoleWorktrees,
};

mod accept;
mod agent;
mod blobs;
pub mod candidate;
mod candidate_build;
mod ci;
mod envelope;
mod gate;
mod inputs;
mod merge;
pub mod ports;
mod publish;
mod result;
mod step;
mod usage;
mod verify;
mod workspace;

pub use step::{StepHandler, StepOutcome};

/// T16 compile stub: the implementer moves the scan into `spawn_blocking`.
pub async fn scan_for_tokens(
    content: Vec<u8>,
    attempts: Vec<olympus_domain::ids::AttemptId>,
) -> Result<bool, tokio::task::JoinError> {
    Ok(olympus_domain::delivery::holds_attempt_token(
        &content, &attempts,
    ))
}

/// What the steps of the delivery act through.
pub struct DeliveryPorts {
    pub agents: Arc<dyn ports::AgentLedger>,
    pub sources: Arc<dyn ports::RunSources>,
    pub roles: Arc<RoleWorktrees>,
    pub verification: Arc<VerificationService>,
    pub inputs: Arc<dyn AttemptInputs>,
    pub briefs: Arc<dyn BriefLedger>,
    pub profiles: Arc<dyn RoleProfiles>,
    pub records: Arc<dyn AttemptRecords>,
    pub usage: Arc<dyn UsageLedger>,
    pub jobs: Arc<JobRunner>,
    pub job_ledger: Arc<dyn JobLedger>,
    pub catalog: Arc<dyn ArtifactCatalog>,
    pub store: Arc<dyn ArtifactStore>,
    pub gates: Arc<dyn ports::GateLedger>,
    pub ci: Arc<dyn ports::CiLedger>,
    pub tools: Arc<ToolExecutor>,
    pub tool_ledger: Arc<dyn ToolLedger>,
    pub github: Arc<dyn GithubApi>,
    pub candidate: candidate::CandidatePorts,
}

/// The waits of the steps that look at external work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeliverySettings {
    pub tool_wait: Duration,
    pub tool_poll: Duration,
    pub ci_timeout: Duration,
    pub merge_timeout: Duration,
    pub owner_merge_timeout: Duration,
    pub candidate_timeout: Duration,
}

impl Default for DeliverySettings {
    fn default() -> Self {
        Self {
            tool_wait: Duration::from_secs(600),
            tool_poll: Duration::from_secs(1),
            ci_timeout: Duration::from_secs(1800),
            merge_timeout: Duration::from_secs(1800),
            owner_merge_timeout: Duration::from_secs(604_800),
            candidate_timeout: Duration::from_secs(3600),
        }
    }
}

/// Runs the steps of the agent delivery workflow.
pub struct DeliverySteps {
    ports: DeliveryPorts,
    settings: DeliverySettings,
    redactor: Redactor,
    clock: SharedClock,
}

impl DeliverySteps {
    pub fn new(
        ports: DeliveryPorts,
        settings: DeliverySettings,
        redactor: Redactor,
        clock: SharedClock,
    ) -> Self {
        Self {
            ports,
            settings,
            redactor,
            clock,
        }
    }
}
