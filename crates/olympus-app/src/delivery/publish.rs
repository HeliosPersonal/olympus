//! What the CI step sends out: the scan of everything that a push would carry, the push, the
//! pull request and the dispatch, each as a tool call that the tool worker performs.

use chrono::{DateTime, TimeDelta, Utc};
use olympus_domain::{
    evidence::VerdictRow,
    tools::{
        CI_ENVIRONMENT, Operation, OperationKind, OperationRole, ToolDenied, ToolGrant, ToolRequest,
    },
    workflow::role_branch::integration_branch_name,
};
use uuid::Uuid;

use super::{
    DeliverySteps,
    ports::{CallStatus, RunFacts},
    scan_for_tokens,
    step::{Halt, actor, ledger, permanent, transient},
};
use crate::{
    execution::Claim,
    tools::{GrantError, Submission},
    verification::PublishError,
    worktrees::ports::WorktreeGitError,
};

/// One publication of a verified commit.
pub(super) struct Published<'a> {
    pub claim: &'a Claim,
    pub facts: &'a RunFacts,
    pub verdict: &'a VerdictRow,
    pub repository: &'a str,
}

fn grant_failure(cause: GrantError) -> Halt {
    match cause {
        GrantError::LeaseLost | GrantError::Adapter(_) => transient("tool grant", &cause),
        cause => permanent(&format!("tool grant: {cause}")),
    }
}

impl DeliverySteps {
    /// Refuses a commit whose history holds a token of an attempt of the run. It runs before
    /// any grant, tool call or provider call.
    async fn scan_pushed(&self, published: &Published<'_>) -> Result<(), Halt> {
        let claim = published.claim;
        let attempts = self.ports.gates.attempt_ids(claim.run_id).await;
        let attempts = attempts.map_err(ledger)?;
        let content = self
            .ports
            .sources
            .pushed_content(
                &published.facts.project_slug,
                &published.facts.source_revision,
                &published.verdict.composed_commit_sha,
            )
            .await;
        let content = match content {
            Ok(content) => content,
            // What is too large to scan is not published either.
            Err(WorktreeGitError::BundleTooLarge(_)) => {
                return Err(self.block(claim, "untrusted_result").await);
            }
            Err(cause) => return Err(transient("pushed history", &cause)),
        };
        match scan_for_tokens(content, attempts).await {
            Ok(false) => Ok(()),
            Ok(true) => Err(self.block(claim, "untrusted_result").await),
            Err(cause) => Err(transient("pushed history scan", &cause)),
        }
    }

    /// A call that failed, was denied or did not end in time is tried again, and blocks the
    /// run at the last attempt.
    async fn tool_failed(&self, published: &Published<'_>) -> Halt {
        let claim = published.claim;
        if claim.attempt_no < published.facts.step_max_attempts {
            return transient("tool call", &"it did not succeed");
        }
        self.block(claim, "tool_failed").await
    }

    /// Returns when the call has succeeded. The step stays claimed meanwhile, because the
    /// worker performs a call only then.
    async fn wait_for(&self, published: &Published<'_>, call: Uuid) -> Result<CallStatus, Halt> {
        let limit = TimeDelta::from_std(self.settings.tool_wait).unwrap_or(TimeDelta::MAX);
        let started = self.clock.now();
        loop {
            let status = self.ports.ci.call(call).await.map_err(ledger)?;
            match status.state.as_str() {
                "succeeded" => return Ok(status),
                "failed" | "denied" => break,
                _ if self.clock.now() - started >= limit => break,
                _ => tokio::time::sleep(self.settings.tool_poll).await,
            }
        }
        Err(self.tool_failed(published).await)
    }

    /// Scans and pushes the composed commit, unless a push of it succeeded.
    pub(super) async fn push(&self, published: &Published<'_>) -> Result<(), Halt> {
        let claim = published.claim;
        let head = &published.verdict.composed_commit_sha;
        let pushed = self
            .ports
            .ci
            .succeeded_call(
                claim.run_id,
                None,
                OperationKind::GitPush,
                published.repository,
                head,
            )
            .await
            .map_err(ledger)?;
        if pushed.is_some() {
            return Ok(());
        }
        self.scan_pushed(published).await?;
        let publication = self
            .ports
            .verification
            .publish(
                &actor(claim),
                claim,
                published.verdict.id,
                published.repository,
            )
            .await;
        let call = match publication {
            Ok(publication) => publication.call_id,
            Err(
                PublishError::UnknownVerdict
                | PublishError::NotPassing
                | PublishError::Invalidated(_),
            ) => return Err(self.block(claim, "verdict_not_current").await),
            Err(PublishError::Denied(_)) => return Err(self.block(claim, "tool_denied").await),
            Err(PublishError::Grant(cause)) => return Err(grant_failure(cause)),
            Err(cause) => return Err(transient("publication", &cause)),
        };
        self.wait_for(published, call).await?;
        Ok(())
    }

    /// Submits one call of the integration role.
    async fn submit(
        &self,
        published: &Published<'_>,
        grant: &ToolGrant,
        request_id: String,
        operation: Operation,
    ) -> Result<Submission, Halt> {
        let claim = published.claim;
        let branch = integration_branch_name(&published.facts.task_key, claim.run_id)
            .ok_or_else(|| permanent("the task key gives no branch"))?;
        let request = ToolRequest {
            request_id,
            grant_id: grant.id,
            role: OperationRole::Integration,
            repository: published.repository.to_owned(),
            environment: CI_ENVIRONMENT.to_owned(),
            version: grant.version.clone(),
            worktree: None,
            branch,
            operation,
        };
        let submitted = self.ports.tools.submit(claim, request).await;
        submitted.map_err(|cause| transient("tool call", &cause))
    }

    /// Waits for a submitted call. A denied one blocks the run.
    async fn finish(
        &self,
        published: &Published<'_>,
        submitted: Submission,
    ) -> Result<CallStatus, Halt> {
        match submitted {
            Submission::Accepted(id) | Submission::Existing { id, .. } => {
                self.wait_for(published, id).await
            }
            Submission::Denied(_) => Err(self.block(published.claim, "tool_denied").await),
        }
    }

    /// Opens the pull request and starts CI for this step, each once. Returns when the
    /// dispatch was acknowledged.
    pub(super) async fn start_ci(
        &self,
        published: &Published<'_>,
        workflow: &str,
    ) -> Result<DateTime<Utc>, Halt> {
        let claim = published.claim;
        let head = &published.verdict.composed_commit_sha;
        let ci = &self.ports.ci;
        let open = ci.has_pull_request(claim.run_id).await.map_err(ledger)?;
        let started = ci
            .succeeded_call(
                claim.run_id,
                Some(claim.step_id),
                OperationKind::CiStart,
                published.repository,
                head,
            )
            .await
            .map_err(ledger)?;
        let status = match started {
            Some(status) if open => status,
            started => {
                let grant = self
                    .ports
                    .tool_ledger
                    .issue_grant(
                        &actor(claim),
                        claim,
                        OperationRole::Integration,
                        published.repository,
                        TimeDelta::hours(1),
                    )
                    .await
                    .map_err(grant_failure)?;
                if !open {
                    let operation = Operation::PrOpen {
                        base: "main".to_owned(),
                        title: format!("{}: verified changes", published.facts.task_key),
                        body: format!(
                            "Olympus run {}\nDeveloper commit {}\nQA commit {}\n",
                            claim.run_id, published.verdict.developer_sha, published.verdict.qa_sha
                        ),
                    };
                    let id = format!("ci-pr-{head}");
                    match self.submit(published, &grant, id, operation).await? {
                        // The run has its pull request already, so the step goes on.
                        Submission::Denied(ToolDenied::PullRequestExists) => {}
                        submitted => {
                            self.finish(published, submitted).await?;
                        }
                    }
                }
                match started {
                    Some(status) => status,
                    None => {
                        let operation = Operation::CiStart {
                            workflow: workflow.to_owned(),
                            head_sha: head.clone(),
                        };
                        let id = format!("ci-start-{head}");
                        let submitted = self.submit(published, &grant, id, operation).await?;
                        self.finish(published, submitted).await?
                    }
                }
            }
        };
        status
            .finished_at
            .ok_or_else(|| transient("CI dispatch", &"it has no end time"))
    }
}
