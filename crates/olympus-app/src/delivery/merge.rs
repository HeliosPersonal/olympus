//! The merge step. It brings the verified commit to `main` through the integration pull request,
//! or waits for the owner to do so, and then checks that the merged tree is the verified one.
//! Every execution reads the pull request before it writes.

use chrono::{DateTime, Utc};
use olympus_domain::{
    evidence::VerdictRow,
    tools::{CheckState, Permissions, PrState, ReviewState, aggregate_checks, aggregate_reviews},
};
use serde_json::json;

use super::{
    DeliverySteps,
    candidate::{MergeFacts, MergePull, MergeRecord, PullFacts},
    ports::RunFacts,
    step::{Halt, StepOutcome, ledger},
};
use crate::{
    agent_jobs::ports::DeferReason,
    execution::Claim,
    tools::{GithubError, InstallationToken},
};

const MAIN: &str = "main";

/// The repository of the project and the workflow file that builds its candidates.
pub(super) struct BuildTarget {
    pub(super) repository: String,
    pub(super) workflow: String,
    pub(super) facts: MergeFacts,
}

/// The file of a workflow reference that runs on `main` of the repository.
fn workflow_file<'a>(reference: &'a str, repository: &str) -> Option<&'a str> {
    reference
        .strip_prefix(repository)?
        .strip_prefix("/.github/workflows/")?
        .strip_suffix("@refs/heads/main")
        .filter(|file| !file.contains('/'))
        .filter(|file| file.ends_with(".yml") || file.ends_with(".yaml"))
}

/// What one execution of the step merges.
struct Merge<'a> {
    claim: &'a Claim,
    repository: String,
    verdict: VerdictRow,
    record: MergeRecord,
}

impl DeliverySteps {
    pub(super) async fn build_target(
        &self,
        claim: &Claim,
        facts: &RunFacts,
    ) -> Result<BuildTarget, Halt> {
        let Some(project) = &facts.repository else {
            return Err(self.block(claim, "repository_missing").await);
        };
        let repository = project.repository.clone();
        let facts = self.ports.candidate.ledger.facts(claim).await;
        let facts = facts.map_err(ledger)?;
        let workflow = match facts.source_workflows.as_slice() {
            [only] => workflow_file(only, &repository).map(str::to_owned),
            _ => None,
        };
        let Some(workflow) = workflow else {
            return Err(self.block(claim, "candidate_workflow_unknown").await);
        };
        Ok(BuildTarget {
            repository,
            workflow,
            facts,
        })
    }

    pub(super) async fn merge_step(
        &self,
        claim: &Claim,
        facts: &RunFacts,
    ) -> Result<StepOutcome, Halt> {
        self.require_live(claim).await?;
        let verdict = self.passing_verdict(claim).await?;
        let target = self.build_target(claim, facts).await?;
        let Some(pull) = target.facts.pull else {
            return Err(self.block(claim, "pull_request_missing").await);
        };
        let record = self
            .ports
            .candidate
            .ledger
            .open(claim, verdict.id, &verdict.composed_commit_sha)
            .await
            .map_err(ledger)?;
        let merge = Merge {
            claim,
            repository: target.repository,
            verdict,
            record,
        };
        let (token, current) = match self.read_pull(&merge.repository, pull.number).await {
            Ok(read) => read,
            Err(cause) => return Err(self.unread(&merge, &cause).await),
        };
        match current.state {
            PrState::Merged => return self.confirm(&merge, &token, current).await,
            PrState::Closed => return Err(self.block(claim, "pull_request_closed").await),
            PrState::Open => {}
        }
        if let Some((token, merged)) = self
            .require_unmoved(&merge, &token, pull.number, &current)
            .await?
        {
            return self.confirm(&merge, &token, merged).await;
        }
        if self
            .owner_needed(&merge, &token, target.facts.auto_merge, &pull)
            .await?
        {
            return Err(self
                .wait_for_owner(&merge, DeferReason::OwnerMergePending)
                .await);
        }
        self.merge_verified(&merge, &token, pull.number).await
    }

    async fn read_pull(
        &self,
        repository: &str,
        number: i32,
    ) -> Result<(InstallationToken, MergePull), GithubError> {
        let permissions = Permissions::from([
            ("contents", "read"),
            ("pull_requests", "read"),
            ("checks", "read"),
        ]);
        let token = self
            .ports
            .github
            .installation_token(repository, &permissions)
            .await?;
        let pull = self
            .ports
            .candidate
            .github
            .merge_pull(&token, number)
            .await?;
        Ok((token, pull))
    }

    /// Blocks when the head is not the verified commit or `main` is not the verified base, or
    /// when a blocking finding was raised since the verdict. Returns the pull request when it
    /// was merged while the step read.
    async fn require_unmoved(
        &self,
        merge: &Merge<'_>,
        token: &InstallationToken,
        pull_number: i32,
        pull: &MergePull,
    ) -> Result<Option<(InstallationToken, MergePull)>, Halt> {
        let claim = merge.claim;
        if pull.head_sha != merge.verdict.composed_commit_sha {
            return Err(self.block(claim, "head_moved").await);
        }
        let main = match self.ports.github.branch_head(token, MAIN).await {
            Ok(main) => main,
            Err(cause) => return Err(self.unread(merge, &cause).await),
        };
        if pull.base_ref != MAIN || main.as_deref() != Some(merge.verdict.base_sha.as_str()) {
            // The merge of the owner moves `main` too.
            return match self.read_pull(&merge.repository, pull_number).await {
                Ok((token, pull)) if pull.state == PrState::Merged => Ok(Some((token, pull))),
                Ok(_) => Err(self.block(claim, "base_moved").await),
                Err(cause) => Err(self.unread(merge, &cause).await),
            };
        }
        let findings = self
            .ports
            .candidate
            .ledger
            .blocking_findings(claim.run_id, merge.verdict.id)
            .await
            .map_err(ledger)?;
        if findings > 0 {
            return Err(self.block(claim, "merge_blocked_finding").await);
        }
        Ok(None)
    }

    async fn owner_needed(
        &self,
        merge: &Merge<'_>,
        token: &InstallationToken,
        auto_merge: bool,
        pull: &PullFacts,
    ) -> Result<bool, Halt> {
        if !auto_merge
            || !pull.flagged_paths.is_empty()
            || pull.flagged_head_sha != merge.verdict.composed_commit_sha
        {
            return Ok(true);
        }
        match self.ports.github.reviews(token, pull.number).await {
            Ok(reviews) => Ok(aggregate_reviews(&reviews) == ReviewState::ChangesRequested),
            Err(cause) => Err(self.unread(merge, &cause).await),
        }
    }

    /// Merges once the checks of the verified head passed. The time limit counts from the
    /// first execution that needs no owner, and only a read that shows the pull request open
    /// ends the wait.
    async fn merge_verified(
        &self,
        merge: &Merge<'_>,
        token: &InstallationToken,
        number: i32,
    ) -> Result<StepOutcome, Halt> {
        let claim = merge.claim;
        let ledger_port = &self.ports.candidate.ledger;
        let owned_at = ledger_port.own_merge(claim.run_id).await.map_err(ledger)?;
        let head = &merge.verdict.composed_commit_sha;
        let checks = match self.ports.github.check_runs(token, head).await {
            Ok(checks) => checks,
            Err(cause) => {
                tracing::warn!(%cause, "the checks were not read");
                return Err(self.wait_for_merge(merge, owned_at).await);
            }
        };
        match aggregate_checks(&checks) {
            CheckState::Success => {}
            CheckState::Failure => return Err(self.block(claim, "checks_failed").await),
            CheckState::None | CheckState::Pending => {
                return Err(self.wait_for_merge(merge, owned_at).await);
            }
        }
        let permissions = Permissions::from([("contents", "write"), ("pull_requests", "write")]);
        let github = &self.ports.github;
        let write = match github
            .installation_token(&merge.repository, &permissions)
            .await
        {
            Ok(write) => write,
            Err(cause) => {
                tracing::warn!(%cause, "no token for the merge");
                return Err(self.wait_for_merge(merge, owned_at).await);
            }
        };
        ledger_port.require_writable(claim).await.map_err(ledger)?;
        let api = &self.ports.candidate.github;
        if let Err(cause) = api.merge(&write, number, head).await {
            tracing::warn!(%cause, "the merge is not confirmed");
            // The next execution reads whether it was merged. Past the limit, read now.
            if !self.overdue(owned_at, self.settings.merge_timeout) {
                return Err(self.wait_for_merge(merge, owned_at).await);
            }
        }
        match self.read_pull(&merge.repository, number).await {
            Ok((token, pull)) if pull.state == PrState::Merged => {
                self.confirm(merge, &token, pull).await
            }
            Ok(_) => Err(self.wait_for_merge(merge, owned_at).await),
            Err(cause) => Err(self.unread(merge, &cause).await),
        }
    }

    /// The pull request is merged, by Olympus or by the owner.
    async fn confirm(
        &self,
        merge: &Merge<'_>,
        token: &InstallationToken,
        pull: MergePull,
    ) -> Result<StepOutcome, Halt> {
        let claim = merge.claim;
        let Some(merged_sha) = pull.merge_commit_sha else {
            return Err(self.wait_for_owner(merge, DeferReason::MergePending).await);
        };
        if pull.base_ref != MAIN {
            return Err(self.block(claim, "base_moved").await);
        }
        let api = &self.ports.candidate.github;
        let tree = match api.commit_tree(token, &merged_sha).await {
            Ok(tree) => tree,
            Err(cause) => return Err(self.unread(merge, &cause).await),
        };
        if tree != merge.verdict.composed_tree_sha {
            let detail = json!({
                "merged_sha": merged_sha,
                "merged_tree_sha": tree,
                "verified_tree_sha": merge.verdict.composed_tree_sha,
            });
            return Err(self.block_with(claim, "merged_tree_mismatch", detail).await);
        }
        self.ports
            .candidate
            .ledger
            .merged(claim.run_id, &merged_sha, &tree)
            .await
            .map_err(ledger)?;
        let mut outcome = StepOutcome::succeeded(Vec::new());
        outcome.detail = json!({"merged_sha": merged_sha, "merged_tree_sha": tree});
        Ok(outcome)
    }

    /// A read failed before it is known that the merge is Olympus's to make.
    async fn unread(&self, merge: &Merge<'_>, cause: &GithubError) -> Halt {
        tracing::warn!(%cause, "the pull request was not read");
        self.wait_for_owner(merge, DeferReason::MergePending).await
    }

    /// Waits as long as an owner may take.
    async fn wait_for_owner(&self, merge: &Merge<'_>, reason: DeferReason) -> Halt {
        let since = merge.record.created_at;
        let limit = self.settings.owner_merge_timeout;
        self.wait(merge.claim, reason, since, limit, "owner_merge_timeout")
            .await
    }

    async fn wait_for_merge(&self, merge: &Merge<'_>, since: DateTime<Utc>) -> Halt {
        let limit = self.settings.merge_timeout;
        let reason = DeferReason::MergePending;
        self.wait(merge.claim, reason, since, limit, "merge_timeout")
            .await
    }
}
