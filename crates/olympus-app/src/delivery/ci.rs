//! The CI step. It publishes the verified commit, starts CI once and then only looks: between
//! two looks the step is deferred, so it holds no lease and uses up no attempt.

use chrono::{DateTime, TimeDelta, Utc};
use olympus_domain::{
    delivery::CiConclusion,
    tools::{CheckRun, CheckState, Permissions, aggregate_checks, ci_input},
    workflow::{failure::FailureClass, step_result::StepResult},
};
use serde_json::{Value, json};

use super::{
    DeliverySteps,
    ports::RunFacts,
    publish::Published,
    step::{Halt, StepOutcome, actor, ledger, transient},
};
use crate::{
    agent_jobs::ports::DeferReason, execution::Claim, tools::GithubError,
    verification::CurrentVerdictError,
};

/// What the dispatched run and the checks of the head say, once both are finished.
struct Concluded {
    conclusion: CiConclusion,
    run_conclusion: String,
    checks: Vec<CheckRun>,
}

impl DeliverySteps {
    pub(super) async fn ci_step(
        &self,
        claim: &Claim,
        facts: &RunFacts,
    ) -> Result<StepOutcome, Halt> {
        self.require_live(claim).await?;
        let current = self
            .ports
            .verification
            .reader()
            .current_passing_verdict(claim.project_id, claim.run_id)
            .await;
        let verdict = match current {
            Ok(verdict) => verdict,
            Err(CurrentVerdictError::Read(cause)) => return Err(transient("verdict", &cause)),
            Err(_) => return Err(self.block(claim, "verdict_not_current").await),
        };
        let Some(project) = &facts.repository else {
            return Err(self.block(claim, "repository_missing").await);
        };
        let published = Published {
            claim,
            facts,
            verdict: &verdict,
            repository: &project.repository,
        };
        self.scan_pushed(&published).await?;
        self.push(&published).await?;
        let dispatched = self.start_ci(&published, &project.ci_workflow).await?;
        let head = &verdict.composed_commit_sha;
        match self.look(claim, &project.repository, head).await {
            Ok(Some(concluded)) => self.conclude(claim, head, concluded).await,
            Ok(None) => Err(self.pending(claim, dispatched).await),
            Err(cause) => {
                tracing::warn!(%cause, "CI was not read");
                Err(self.pending(claim, dispatched).await)
            }
        }
    }

    /// Reads once. The run is the newest one that was dispatched for this step and head.
    async fn look(
        &self,
        claim: &Claim,
        repository: &str,
        head: &str,
    ) -> Result<Option<Concluded>, GithubError> {
        let permissions = Permissions::from([("actions", "read"), ("checks", "read")]);
        let github = &self.ports.github;
        let token = github.installation_token(repository, &permissions).await?;
        let title = format!(
            "olympus {}",
            ci_input(claim.run_id, "ci", claim.iteration, head)
        );
        let run = github
            .workflow_runs(&token, head)
            .await?
            .into_iter()
            .filter(|run| run.display_title == title && run.head_sha == head)
            .max_by_key(|run| run.run_id);
        let Some(run_conclusion) = run
            .filter(|run| run.status == "completed")
            .and_then(|run| run.conclusion)
        else {
            return Ok(None);
        };
        let checks = github.check_runs(&token, head).await?;
        let conclusion = match aggregate_checks(&checks) {
            _ if run_conclusion != "success" => CiConclusion::Failure,
            CheckState::Success => CiConclusion::Success,
            CheckState::Failure => CiConclusion::Failure,
            CheckState::None | CheckState::Pending => return Ok(None),
        };
        Ok(Some(Concluded {
            conclusion,
            run_conclusion,
            checks,
        }))
    }

    async fn conclude(
        &self,
        claim: &Claim,
        head: &str,
        concluded: Concluded,
    ) -> Result<StepOutcome, Halt> {
        let conclusion = match concluded.conclusion {
            CiConclusion::Success => "success",
            CiConclusion::Failure => {
                let before = self.ports.agents.ci_receipt(claim.run_id).await;
                let unchanged = before.map_err(ledger)?.is_some_and(|receipt| {
                    receipt.conclusion == CiConclusion::Failure && receipt.head_sha == head
                });
                if unchanged {
                    return Err(self.block(claim, "ci_failed_unchanged").await);
                }
                "failure"
            }
        };
        let checks: Vec<Value> = concluded
            .checks
            .iter()
            .map(|check| json!({"status": check.status, "conclusion": check.conclusion}))
            .collect();
        let mut outcome = StepOutcome::succeeded(Vec::new());
        outcome.detail = json!({
            "ci_conclusion": conclusion,
            "head_sha": head,
            "run_conclusion": concluded.run_conclusion,
            "checks": checks,
        });
        Ok(outcome)
    }

    /// CI has not concluded. The time limit counts from the stored dispatch, so that a
    /// restart does not extend it.
    async fn pending(&self, claim: &Claim, dispatched: DateTime<Utc>) -> Halt {
        let limit = TimeDelta::from_std(self.settings.ci_timeout).unwrap_or(TimeDelta::MAX);
        if self.clock.now() - dispatched >= limit {
            return self.block(claim, "ci_timeout").await;
        }
        let deferred = self
            .ports
            .job_ledger
            .defer(&actor(claim), claim, DeferReason::CiPending)
            .await;
        if let Err(cause) = deferred {
            return transient("CI wait", &cause);
        }
        // The engine discards this result of a deferred step as stale.
        Halt(StepResult::Failed {
            class: FailureClass::Transient,
            message: "CI has not concluded".to_owned(),
        })
    }
}
