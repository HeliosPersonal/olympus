//! An agent step: the inputs of its role, one isolated Job, and what is taken from its result.
//! Everything that can be refused without paying is checked before the Job.

use olympus_domain::{
    agent_contract::ResultStatus, agent_jobs::AttemptOutcome, profiles::ProfileRevision,
    workflow::roles::Role,
};
use uuid::Uuid;

use super::{
    DeliverySteps,
    ports::RunFacts,
    step::{Halt, StepOutcome, ledger, transient},
};
use crate::{
    agent_jobs::{JobEnd, ports::JobRequest},
    execution::Claim,
    workflow::{
        attempt_pin::PinError,
        ledger::{AnalystBriefRow, ContextPackRow},
    },
};

/// One attempt of a role.
pub(super) struct AgentStep<'a> {
    pub claim: &'a Claim,
    pub facts: &'a RunFacts,
    pub role: Role,
}

/// The documents that the role works from.
#[derive(Default)]
pub(super) struct Documents {
    pub brief: Option<AnalystBriefRow>,
    pub pack: Option<ContextPackRow>,
}

impl DeliverySteps {
    pub(super) async fn agent_step(
        &self,
        claim: &Claim,
        facts: &RunFacts,
        role: Role,
    ) -> Result<StepOutcome, Halt> {
        let step = AgentStep { claim, facts, role };
        if self.document_exists(&step).await? {
            return Ok(StepOutcome::succeeded(Vec::new()));
        }
        let profile = self.profile(&step).await?;
        let grant = self.grant(&step).await?;
        self.check_token_budget(&step, &profile).await?;
        let documents = self.documents(&step).await?;
        let mut workspace = self.workspace(&step).await?;
        let inputs = self.role_inputs(&step, &documents, &workspace).await?;
        let envelope = self
            .envelope(&step, &profile, &documents, &mut workspace, inputs)
            .await?;
        self.ports
            .records
            .pin(&envelope)
            .await
            .map_err(|cause| transient("attempt records", &cause))?;

        let request = JobRequest {
            claim,
            grant_id: grant,
            envelope: &envelope,
        };
        let end = self
            .ports
            .jobs
            .run(&request)
            .await
            .map_err(|cause| transient("agent Job ledger", &cause))?;
        if let JobEnd::Finished(outcome) = &end {
            self.record_usage(&step, &envelope, outcome).await;
        }
        // Of a Job that did not succeed only the usage is read.
        if end != JobEnd::Finished(AttemptOutcome::Succeeded) {
            return Err(Halt(end.step_result()));
        }
        self.require_live(claim).await?;

        let produced = self.produced(&step, &envelope).await?;
        self.record_client(&step, &envelope, &produced).await?;
        // Stored before the work is taken, so that a refused or lost import keeps the report.
        self.record_result(&step, &workspace, &produced).await?;
        if produced.body.status == ResultStatus::Failed {
            return Err(self.block(claim, "agent_reported_failure").await);
        }
        self.accept(&step, &workspace, &produced).await?;
        Ok(StepOutcome::succeeded(produced.artifacts))
    }

    /// The explorer and the analyst run no Job when their document is already there.
    async fn document_exists(&self, step: &AgentStep<'_>) -> Result<bool, Halt> {
        let (project, run) = (step.claim.project_id, step.claim.run_id);
        let briefs = &self.ports.briefs;
        let exists = match step.role {
            Role::Explorer => briefs
                .pack_for_run(project, run, &step.facts.source_revision)
                .await
                .map(|pack| pack.is_some()),
            Role::Analyst => briefs
                .current_brief(project, run)
                .await
                .map(|brief| brief.is_some()),
            _ => Ok(false),
        };
        exists.map_err(|cause| transient("brief ledger", &cause))
    }

    /// The profile whose key is the role name.
    async fn profile(&self, step: &AgentStep<'_>) -> Result<ProfileRevision, Halt> {
        let latest = self
            .ports
            .profiles
            .latest(step.claim.project_id, step.role.as_str())
            .await
            .map_err(|cause| transient("role profiles", &cause))?;
        match latest.filter(|revision| revision.profile.role == step.role) {
            Some(revision) => Ok(revision),
            None => Err(self.block(step.claim, "profile_missing").await),
        }
    }

    async fn grant(&self, step: &AgentStep<'_>) -> Result<Uuid, Halt> {
        let grant = self
            .ports
            .job_ledger
            .current_grant(step.claim.project_id)
            .await
            .map_err(|cause| transient("agent Job ledger", &cause))?;
        match grant {
            Some(grant) => Ok(grant),
            None => Err(self.block(step.claim, "execution_grant_missing").await),
        }
    }

    async fn documents(&self, step: &AgentStep<'_>) -> Result<Documents, Halt> {
        let (claim, project, run) = (step.claim, step.claim.project_id, step.claim.run_id);
        let briefs = &self.ports.briefs;
        let source = &step.facts.source_revision;
        let unreadable = |cause| transient("brief ledger", &cause);
        match step.role {
            Role::Explorer => Ok(Documents::default()),
            Role::Analyst => {
                let pack = briefs
                    .pack_for_run(project, run, source)
                    .await
                    .map_err(unreadable)?
                    .ok_or_else(|| transient("context pack", &"the run has none"))?;
                Ok(Documents {
                    brief: None,
                    pack: Some(pack),
                })
            }
            Role::Developer | Role::Qa | Role::Oracle => {
                let pinned = self
                    .ports
                    .inputs
                    .pin_attempt_inputs(claim, step.role, source);
                let pin = match pinned.await {
                    Ok(pin) => pin,
                    Err(PinError::Rejected(_)) => {
                        return Err(self.block(claim, "inputs_unavailable").await);
                    }
                    Err(PinError::Adapter(cause)) => {
                        return Err(transient("attempt inputs", &cause));
                    }
                };
                let brief = briefs
                    .current_brief(project, run)
                    .await
                    .map_err(unreadable)?
                    .filter(|brief| brief.id == pin.brief_id)
                    .ok_or_else(|| transient("analyst brief", &"not the pinned one"))?;
                let pack = briefs
                    .pack(project, run, pin.context_pack_id)
                    .await
                    .map_err(unreadable)?
                    .ok_or_else(|| transient("context pack", &"the pinned one is gone"))?;
                Ok(Documents {
                    brief: Some(brief),
                    pack: Some(pack),
                })
            }
        }
    }

    /// Stores what the result reports. A stale worker writes nothing.
    async fn record_result(
        &self,
        step: &AgentStep<'_>,
        workspace: &super::workspace::Workspace,
        produced: &super::result::Produced,
    ) -> Result<(), Halt> {
        let report = self.report(step, workspace, &produced.body);
        self.ports
            .agents
            .record_result(
                step.claim,
                report.findings,
                report.review,
                report.out_of_scope,
            )
            .await
            .map_err(ledger)
    }
}
