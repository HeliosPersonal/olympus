//! Ports of provider accounts, prices and the usage of Jobs.

use async_trait::async_trait;
use olympus_domain::{
    agent_contract::Usage,
    agent_jobs::JobIds,
    domain::actor::Actor,
    ids::{ProjectId, RunId},
    usage::PriceList,
};
use uuid::Uuid;

use crate::execution::AdapterError;

/// A subscription account of the Claude Code client, one Job at a time.
pub struct NewProviderAccount {
    pub name: String,
    /// The name of the account's Secret, never its content.
    pub secret_ref: String,
    pub monthly_fee_usd_micros: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registered {
    pub project_id: ProjectId,
    pub account_id: Uuid,
    pub created: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reactivated {
    pub account_id: Uuid,
    pub changed: bool,
    pub runs_resumed: usize,
    /// The runs that are still parked because resuming them failed, with the cause.
    pub failed_runs: Vec<(RunId, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisabledAccount {
    pub account_id: Uuid,
    pub changed: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum ProviderAdminError {
    #[error("unknown project")]
    UnknownProject,
    #[error("unknown provider account")]
    UnknownAccount,
    /// `name`, `secret_ref` or `monthly_fee_usd_micros`.
    #[error("invalid {0}")]
    Invalid(&'static str),
    #[error("the name or the Secret belongs to a provider account with other values")]
    Conflict,
    #[error("the provider account is disabled")]
    Disabled,
    #[error("provider administration: {0}")]
    Adapter(AdapterError),
}

/// What the owner decides about provider accounts and prices.
#[async_trait]
pub trait ProviderAdmin: Send + Sync {
    /// Repeating a registration with the same values changes nothing.
    async fn register(
        &self,
        actor: &Actor,
        slug: &str,
        new: NewProviderAccount,
    ) -> Result<Registered, ProviderAdminError>;

    /// Activates an expired account and resumes the runs that wait for a login. A run that
    /// cannot be resumed does not stop the others.
    async fn reactivate(
        &self,
        actor: &Actor,
        slug: &str,
        name: &str,
    ) -> Result<Reactivated, ProviderAdminError>;

    /// Returns the project and the new revision.
    async fn publish_pricing(
        &self,
        actor: &Actor,
        slug: &str,
        prices: PriceList,
    ) -> Result<(ProjectId, i32), ProviderAdminError>;

    /// Takes an account out of use for good.
    async fn disable(
        &self,
        actor: &Actor,
        slug: &str,
        name: &str,
    ) -> Result<DisabledAccount, ProviderAdminError>;
}

/// What one attempt used, as its transcript reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptUsage {
    pub model: String,
    pub usage: Usage,
    pub turn_count: u32,
    /// The Job succeeded and reported every count.
    pub complete: bool,
}

/// Whether the token budget of a run allows another Job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenGate {
    Within,
    Exhausted { reported_tokens: u64 },
}

#[derive(Debug, thiserror::Error)]
#[error("usage ledger: {0}")]
pub struct UsageError(pub AdapterError);

/// The usage of the attempts and the token budget of their runs.
#[async_trait]
pub trait UsageLedger: Send + Sync {
    /// Stores the usage of the attempt once and returns whether this call stored it.
    async fn record(&self, ids: &JobIds, usage: &AttemptUsage) -> Result<bool, UsageError>;

    /// Compares the reported input and output of the run with `max_run_tokens`. A pass with
    /// Jobs whose usage is unknown records that once for the run.
    async fn check_run_tokens(
        &self,
        actor: &Actor,
        ids: &JobIds,
        max_run_tokens: u64,
    ) -> Result<TokenGate, UsageError>;
}
