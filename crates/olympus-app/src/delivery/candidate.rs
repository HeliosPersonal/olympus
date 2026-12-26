//! Ports of the steps that merge the verified pull request and prepare the release candidate.

use std::{collections::BTreeMap, sync::Arc};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_domain::{ids::RunId, tools::PrState};
use uuid::Uuid;

use super::ports::DeliveryLedgerError;
use crate::{
    execution::Claim,
    release::ReleaseEvidence,
    tools::{GithubError, InstallationToken},
};

/// The integration pull request of a run, as the tools recorded it.
#[derive(Debug, Clone)]
pub struct PullFacts {
    pub number: i32,
    pub flagged_paths: Vec<String>,
    pub flagged_head_sha: String,
}

#[derive(Debug, Clone)]
pub struct MergeFacts {
    pub auto_merge: bool,
    /// Distinct, of the release targets whose source repository is the project repository.
    pub source_workflows: Vec<String>,
    pub pull: Option<PullFacts>,
}

/// What a run has stored of its merge and its build.
#[derive(Debug, Clone)]
pub struct MergeRecord {
    pub verdict_id: Uuid,
    pub head_sha: String,
    pub merged_sha: Option<String>,
    pub merged_tree_sha: Option<String>,
    pub build_sent_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[async_trait]
pub trait MergeLedger: Send + Sync {
    async fn facts(&self, claim: &Claim) -> Result<MergeFacts, DeliveryLedgerError>;

    async fn record(&self, run: RunId) -> Result<Option<MergeRecord>, DeliveryLedgerError>;

    /// Stores the row once; returns the stored one.
    async fn open(
        &self,
        claim: &Claim,
        verdict_id: Uuid,
        head_sha: &str,
    ) -> Result<MergeRecord, DeliveryLedgerError>;

    /// When the merge became Olympus's to make. The first call stores it.
    async fn own_merge(&self, run: RunId) -> Result<DateTime<Utc>, DeliveryLedgerError>;

    /// `LeaseLost` unless, now, the claim is live and its run is not ending. Asked before a
    /// write to `main`.
    async fn require_writable(&self, claim: &Claim) -> Result<(), DeliveryLedgerError>;

    /// The blocking findings raised against the code since the verdict.
    async fn blocking_findings(
        &self,
        run: RunId,
        verdict_id: Uuid,
    ) -> Result<i64, DeliveryLedgerError>;

    async fn merged(
        &self,
        run: RunId,
        sha: &str,
        tree_sha: &str,
    ) -> Result<(), DeliveryLedgerError>;

    /// When the `candidate` step first ran. The first call stores it.
    async fn start_candidate(&self, run: RunId) -> Result<DateTime<Utc>, DeliveryLedgerError>;

    /// True only for the first call: sets `build_sent_at` where it is null. Refuses as
    /// `require_writable` does, in the same transaction.
    async fn claim_build(&self, claim: &Claim) -> Result<bool, DeliveryLedgerError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergePull {
    pub state: PrState,
    pub head_sha: String,
    pub base_ref: String,
    pub merge_commit_sha: Option<String>,
}

/// A dispatched run of a workflow on `main`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MainRun {
    pub display_title: String,
    pub status: String,
    pub conclusion: Option<String>,
}

/// The requests of GitHub that reach `main`. Each uses the repository of its token.
#[async_trait]
pub trait MergeApi: Send + Sync {
    async fn merge_pull(
        &self,
        token: &InstallationToken,
        number: i32,
    ) -> Result<MergePull, GithubError>;

    /// Squash merge, refused by GitHub unless the head is `head_sha`.
    async fn merge(
        &self,
        token: &InstallationToken,
        number: i32,
        head_sha: &str,
    ) -> Result<(), GithubError>;

    async fn commit_tree(
        &self,
        token: &InstallationToken,
        sha: &str,
    ) -> Result<String, GithubError>;

    async fn dispatch_on_main(
        &self,
        token: &InstallationToken,
        workflow_file: &str,
        inputs: &BTreeMap<String, String>,
    ) -> Result<(), GithubError>;

    /// `workflow_dispatch` runs on `main` created since `since`, at most 100.
    async fn main_runs(
        &self,
        token: &InstallationToken,
        workflow_file: &str,
        since: DateTime<Utc>,
    ) -> Result<Vec<MainRun>, GithubError>;
}

pub struct CandidatePorts {
    pub ledger: Arc<dyn MergeLedger>,
    pub github: Arc<dyn MergeApi>,
    pub evidence: Arc<dyn ReleaseEvidence>,
}
