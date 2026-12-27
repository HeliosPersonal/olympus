//! The check runner of the paired verification: a Job without a provider account runs the
//! commands on the composed commit.

use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use futures::{StreamExt, stream};
use olympus_domain::{
    agent_jobs::{AttemptOutcome, JobDenied},
    clock::SharedClock,
    delivery::ContentDigest,
    domain::actor::Actor,
    evidence::{CheckReport, CheckResult, CheckSpec, ExitKind},
    ids::ArtifactId,
    workflow::step_result::ArtifactRef,
};

use super::{CheckJobRequest, JobEnd, JobRunner, run::CHECK_DEADLINE_SECONDS};
use crate::{
    artifacts::{self, ArtifactCatalog, NewArtifact, store::ArtifactStore, store::PutLimits},
    delivery::ports::{AgentLedger, RunSources},
    execution::Claim,
    verification::ports::{CheckRequest, CheckRunner, CheckRunnerError},
    worktrees::ports::WorktreeGitError,
};

const REPORT_NAME: &str = "check-report.json";
const REPORT_MEDIA_TYPE: &str = "application/vnd.olympus.check-report+json";
const MAX_REPORT_BYTES: usize = 8 * 1024 * 1024;
const COMMAND_TIMEOUT_SECONDS: u64 = 900;
/// The environment of a report that no Job made.
const NO_IMAGE: &str = "no-agent-image";

pub struct JobCheckRunner {
    jobs: Arc<JobRunner>,
    sources: Arc<dyn RunSources>,
    agents: Arc<dyn AgentLedger>,
    catalog: Arc<dyn ArtifactCatalog>,
    store: Arc<dyn ArtifactStore>,
    clock: SharedClock,
    actor: Actor,
}

fn unavailable<E: std::error::Error + Send + Sync + 'static>(error: E) -> CheckRunnerError {
    CheckRunnerError::Unavailable(Box::new(error))
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct NoReport(String);

fn no_report(why: impl Into<String>) -> CheckRunnerError {
    unavailable(NoReport(why.into()))
}

/// Every command as one that could not start.
fn missing_toolchain(commands: &[String], image: Option<String>) -> CheckReport {
    let results = commands
        .iter()
        .map(|command| CheckResult {
            command: command.clone(),
            exit_kind: ExitKind::MissingToolchain,
            exit_code: None,
            duration_ms: 0,
            stdout_tail: String::new(),
            stderr_tail: "the agent image of the project cannot be used".to_owned(),
            skipped_tests: Vec::new(),
        })
        .collect();
    CheckReport {
        environment: image.unwrap_or_else(|| NO_IMAGE.to_owned()),
        results,
    }
}

impl JobCheckRunner {
    pub fn new(
        jobs: Arc<JobRunner>,
        sources: Arc<dyn RunSources>,
        agents: Arc<dyn AgentLedger>,
        catalog: Arc<dyn ArtifactCatalog>,
        store: Arc<dyn ArtifactStore>,
        clock: SharedClock,
        actor: Actor,
    ) -> Self {
        Self {
            jobs,
            sources,
            agents,
            catalog,
            store,
            clock,
            actor,
        }
    }

    /// Stores the bundle as an input of the Job. It names no attempt, so that it is never read
    /// as an output of one.
    async fn store_bundle(
        &self,
        claim: &Claim,
        bytes: Vec<u8>,
    ) -> Result<ArtifactId, CheckRunnerError> {
        let meta = NewArtifact {
            project_id: claim.project_id,
            run_id: claim.run_id,
            step_id: None,
            attempt_id: None,
            name: "input.bundle".to_owned(),
            media_type: "application/x-git-bundle".to_owned(),
            created_by: self.actor.clone(),
        };
        let limits = PutLimits {
            max_bytes: bytes.len() as u64,
            expected_sha256: None,
        };
        let body = Box::pin(stream::iter([Ok(Bytes::from(bytes))]));
        artifacts::upload(
            self.catalog.as_ref(),
            self.store.as_ref(),
            self.clock.as_ref(),
            meta,
            body,
            limits,
        )
        .await
        .map(|view| view.id)
        .map_err(unavailable)
    }

    /// The one report that the Job of the attempt uploaded.
    async fn report(&self, claim: &Claim) -> Result<CheckReport, CheckRunnerError> {
        let views = self
            .agents
            .attempt_artifacts(claim)
            .await
            .map_err(unavailable)?;
        let mut reports = views
            .iter()
            .filter(|view| view.name == REPORT_NAME && view.media_type == REPORT_MEDIA_TYPE);
        let (Some(report), None) = (reports.next(), reports.next()) else {
            return Err(no_report("the Job left no single report"));
        };
        let (catalog, store) = (self.catalog.as_ref(), self.store.as_ref());
        artifacts::verify(catalog, store, claim.project_id, report.id)
            .await
            .map_err(unavailable)?;
        let (view, mut object) = artifacts::open(catalog, store, claim.project_id, report.id)
            .await
            .map_err(unavailable)?;
        let mut bytes = Vec::new();
        let mut digest = ContentDigest::default();
        while let Some(chunk) = object.stream.next().await {
            let chunk = chunk.map_err(unavailable)?;
            if bytes.len() + chunk.len() > MAX_REPORT_BYTES {
                return Err(no_report("the report is over 8 MiB"));
            }
            digest.update(&chunk);
            bytes.extend_from_slice(&chunk);
        }
        if !digest.matches(&view.sha256) {
            return Err(no_report("the report is not what was stored"));
        }
        serde_json::from_slice(&bytes).map_err(unavailable)
    }
}

#[async_trait]
impl CheckRunner for JobCheckRunner {
    async fn run(&self, request: &CheckRequest) -> Result<CheckReport, CheckRunnerError> {
        let claim = &request.claim;
        let bundle = self
            .sources
            .commit_bundle(&request.slug, &request.commit_sha)
            .await
            .map_err(|error| match error {
                WorktreeGitError::BundleTooLarge(_) => CheckRunnerError::BundleTooLarge,
                other => unavailable(other),
            })?;
        let input = self.store_bundle(claim, bundle).await?;
        let spec = CheckSpec {
            project_id: request.project_id,
            run_id: request.run_id,
            step_id: request.step_id,
            attempt_id: request.attempt_id,
            bundle: ArtifactRef {
                artifact_id: input,
                name: "input.bundle".to_owned(),
            },
            commit_sha: request.commit_sha.clone(),
            tree_sha: request.tree_sha.clone(),
            commands: request.commands.clone(),
            qa_paths: request.qa_paths.clone(),
            command_timeout_seconds: COMMAND_TIMEOUT_SECONDS,
            deadline_seconds: CHECK_DEADLINE_SECONDS.unsigned_abs(),
        };
        let job = CheckJobRequest {
            claim,
            input,
            spec: serde_json::to_vec(&spec).map_err(unavailable)?,
        };
        let (end, image) = self.jobs.run_checks(&job).await.map_err(unavailable)?;
        match end {
            JobEnd::Finished(AttemptOutcome::Succeeded) => {
                let report = self.report(claim).await?;
                // What the Job says about its own image is not believed.
                Ok(CheckReport {
                    environment: image.ok_or_else(|| no_report("the Job row names no image"))?,
                    ..report
                })
            }
            JobEnd::Finished(AttemptOutcome::ImagePullFailed)
            | JobEnd::Denied(JobDenied::NoImage) => Ok(missing_toolchain(&request.commands, image)),
            JobEnd::Finished(AttemptOutcome::DeadlineExceeded) => Err(CheckRunnerError::TimedOut),
            end => Err(no_report(format!("the check Job ended as {end:?}"))),
        }
    }
}
