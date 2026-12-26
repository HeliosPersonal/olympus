//! The candidate step. It dispatches the build of the merged commit at most once, waits for the
//! candidate that the build records and records the Developer and QA pair of it.

use std::collections::BTreeMap;

use chrono::{DateTime, TimeDelta, Utc};
use olympus_domain::tools::{Permissions, ci_input};
use serde_json::json;

use super::{
    DeliverySteps,
    candidate::{MainRun, MergeRecord},
    merge::BuildTarget,
    ports::RunFacts,
    step::{Halt, StepOutcome, actor, ledger, permanent, transient},
};
use crate::{
    agent_jobs::ports::DeferReason,
    execution::Claim,
    release::{EvidenceError, EvidenceOutcome, PairEvidence},
    tools::{GithubError, InstallationToken},
};

/// How far the clock of GitHub may be behind the dispatch.
const SKEW: TimeDelta = TimeDelta::seconds(300);
/// A listing of this size may be cut.
const PAGE: usize = 100;

/// The one build of a run.
struct Build<'a> {
    claim: &'a Claim,
    target: BuildTarget,
    merged_sha: String,
    merged_tree_sha: String,
    /// The operation key; the run name is `olympus <key>`.
    key: String,
    record: MergeRecord,
    /// When the step first ran: the limit of a build that was not sent counts from here.
    started_at: DateTime<Utc>,
}

impl DeliverySteps {
    pub(super) async fn candidate_step(
        &self,
        claim: &Claim,
        facts: &RunFacts,
    ) -> Result<StepOutcome, Halt> {
        self.require_live(claim).await?;
        let record = self.ports.candidate.ledger.record(claim.run_id).await;
        let Some(record) = record.map_err(ledger)? else {
            return Err(permanent("no merged commit"));
        };
        let (Some(merged_sha), Some(merged_tree_sha)) =
            (record.merged_sha.clone(), record.merged_tree_sha.clone())
        else {
            return Err(permanent("no merged commit"));
        };
        let started_at = self.ports.candidate.ledger.start_candidate(claim.run_id);
        let started_at = started_at.await.map_err(ledger)?;
        let build = Build {
            claim,
            target: self.build_target(claim, facts).await?,
            key: ci_input(claim.run_id, "candidate", claim.iteration, &merged_sha),
            merged_sha,
            merged_tree_sha,
            record,
            started_at,
        };
        let runs = match self.main_runs(&build).await {
            Ok(runs) => runs,
            Err(cause) => return Err(self.build_unread(&build, &cause).await),
        };
        let name = format!("olympus {}", build.key);
        let run = runs.iter().find(|run| run.display_title == name);
        let mut sent_at = build.record.build_sent_at;
        if run.is_none() && sent_at.is_none() {
            // The run may be among those that were cut off.
            if runs.len() >= PAGE {
                return Err(self.build_pending(&build, sent_at).await);
            }
            sent_at = Some(self.dispatch_build(&build).await?);
        }
        if let Some(outcome) = self.record_pair(&build).await? {
            return Ok(outcome);
        }
        let failed = run.is_some_and(|run| {
            run.status == "completed" && run.conclusion.as_deref() != Some("success")
        });
        if failed {
            return Err(self.block(claim, "candidate_build_failed").await);
        }
        Err(self.build_pending(&build, sent_at).await)
    }

    async fn build_token(
        &self,
        build: &Build<'_>,
        level: &'static str,
    ) -> Result<InstallationToken, GithubError> {
        let permissions = Permissions::from([("actions", level)]);
        self.ports
            .github
            .installation_token(&build.target.repository, &permissions)
            .await
    }

    async fn main_runs(&self, build: &Build<'_>) -> Result<Vec<MainRun>, GithubError> {
        let since = build
            .record
            .build_sent_at
            .unwrap_or_else(|| self.clock.now())
            - SKEW;
        let token = self.build_token(build, "read").await?;
        self.ports
            .candidate
            .github
            .main_runs(&token, &build.target.workflow, since)
            .await
    }

    /// Sends the request unless it was sent before. It is stored first, so an unknown outcome
    /// is only ever read. Returns when the build counts as sent.
    async fn dispatch_build(&self, build: &Build<'_>) -> Result<DateTime<Utc>, Halt> {
        let token = match self.build_token(build, "write").await {
            Ok(token) => token,
            Err(cause) => return Err(self.build_unread(build, &cause).await),
        };
        let claim = build.claim;
        let now = self.clock.now();
        let first = self.ports.candidate.ledger.claim_build(claim.run_id).await;
        if !first.map_err(ledger)? {
            return Ok(now);
        }
        let inputs = BTreeMap::from(
            [
                ("source_sha", build.merged_sha.clone()),
                ("olympus_run_id", claim.run_id.to_string()),
                ("olympus_operation_key", build.key.clone()),
            ]
            .map(|(name, value)| (name.to_owned(), value)),
        );
        let sent = self
            .ports
            .candidate
            .github
            .dispatch_on_main(&token, &build.target.workflow, &inputs)
            .await;
        match sent {
            Ok(()) => Ok(now),
            // A request timeout says nothing about what was done.
            Err(cause) if cause.is_definite() && cause != GithubError::Rejected(408) => {
                tracing::warn!(%cause, "the build was refused");
                Err(self.block(claim, "candidate_dispatch_refused").await)
            }
            Err(cause) => {
                tracing::warn!(%cause, "the outcome of the dispatch is unknown");
                Ok(now)
            }
        }
    }

    /// The pair of the candidate, or `None` while the build has not recorded the candidate.
    async fn record_pair(&self, build: &Build<'_>) -> Result<Option<StepOutcome>, Halt> {
        let claim = build.claim;
        let pair = PairEvidence {
            project: claim.project_id,
            run: claim.run_id,
            merged_sha: build.merged_sha.clone(),
            merged_tree_sha: build.merged_tree_sha.clone(),
            verdict_id: build.record.verdict_id,
        };
        let recorded = self
            .ports
            .candidate
            .evidence
            .record_pair_evidence(&actor(claim), pair)
            .await;
        match recorded {
            Ok(
                EvidenceOutcome::Recorded { candidate_id, .. }
                | EvidenceOutcome::Duplicate { candidate_id },
            ) => {
                let mut outcome = StepOutcome::succeeded(Vec::new());
                outcome.detail =
                    json!({"merged_sha": build.merged_sha, "candidate_id": candidate_id});
                Ok(Some(outcome))
            }
            Err(EvidenceError::CandidateNotFound | EvidenceError::SourceMismatch) => Ok(None),
            Err(
                EvidenceError::VerdictNotPassed
                | EvidenceError::TreeMismatch
                | EvidenceError::Conflict,
            ) => Err(self.block(claim, "pair_refused").await),
            Err(cause) => Err(transient("pair evidence", &cause)),
        }
    }

    async fn build_unread(&self, build: &Build<'_>, cause: &GithubError) -> Halt {
        tracing::warn!(%cause, "the build was not read");
        self.build_pending(build, build.record.build_sent_at).await
    }

    async fn build_pending(&self, build: &Build<'_>, sent_at: Option<DateTime<Utc>>) -> Halt {
        let since = sent_at.unwrap_or(build.started_at);
        let limit = self.settings.candidate_timeout;
        let reason = DeferReason::CandidatePending;
        self.wait(build.claim, reason, since, limit, "candidate_timeout")
            .await
    }
}
