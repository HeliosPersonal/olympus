//! The input artifacts of a Job.

use olympus_domain::{
    agent_contract::Responsible,
    delivery::CiConclusion,
    evidence::{CheckResult, ExitKind, VerdictRow},
    workflow::{roles::Role, step_result::ArtifactRef},
};
use serde_json::{Value, json};

use super::{
    DeliverySteps,
    agent::{AgentStep, Documents},
    ports::StoredFinding,
    result::storable_json,
    step::{Halt, ledger, transient},
    workspace::Workspace,
};
use crate::verification::CurrentVerdictError;

const JSON: &str = "application/json";

impl DeliverySteps {
    pub(super) async fn role_inputs(
        &self,
        step: &AgentStep<'_>,
        documents: &Documents,
        workspace: &Workspace,
    ) -> Result<Vec<ArtifactRef>, Halt> {
        let claim = step.claim;
        let unstored = |cause| transient("input artifacts", &cause);
        let mut inputs = Vec::new();
        if matches!(step.role, Role::Explorer | Role::Analyst) {
            let task = json!({
                "schema_version": 1,
                "task_id": step.facts.task_id,
                "task_revision": step.facts.task_revision,
                "source_revision": step.facts.source_revision,
                "context_pack_id": documents.pack.as_ref().map(|pack| pack.id),
                "task": step.facts.task_snapshot,
            });
            let task = storable_json(&self.redactor, &task);
            let bytes = task.to_string().into_bytes();
            let stored = self.store_input(claim, "task.json", JSON, bytes).await;
            inputs.push(stored.map_err(unstored)?);
        }
        let brief = documents.brief.as_ref().map(|brief| brief.artifact_id);
        let pack = documents.pack.as_ref().map(|pack| pack.artifact_id);
        let evidence = workspace
            .verdict
            .as_ref()
            .map(|verdict| verdict.evidence_artifact_id);
        for artifact in [brief, pack, evidence].into_iter().flatten() {
            inputs.push(self.reference(claim, artifact).await.map_err(unstored)?);
        }
        if matches!(step.role, Role::Developer | Role::Qa) && claim.iteration > 0 {
            let bytes = self.rework_findings(step).await?.to_string().into_bytes();
            let stored = self.store_input(claim, "findings.json", JSON, bytes).await;
            inputs.push(stored.map_err(unstored)?);
        }
        Ok(inputs)
    }

    /// Why the run came back: what the Oracle found, the checks that failed and a failed CI.
    async fn rework_findings(&self, step: &AgentStep<'_>) -> Result<Value, Halt> {
        let (project, run) = (step.claim.project_id, step.claim.run_id);
        let responsible = match step.role {
            Role::Qa => Responsible::Qa,
            _ => Responsible::Developer,
        };
        // What is for the other role stays with it.
        let findings: Vec<StoredFinding> = self
            .ports
            .agents
            .oracle_findings(run)
            .await
            .map_err(ledger)?
            .into_iter()
            .filter(|finding| finding.responsible.is_none_or(|to| to == responsible))
            .collect();
        let current = self
            .ports
            .verification
            .reader()
            .current_passing_verdict(project, run)
            .await;
        let (verdict, passed): (Option<VerdictRow>, bool) = match current {
            Ok(verdict) => (Some(verdict), true),
            Err(CurrentVerdictError::Failed(verdict)) => (Some(*verdict), false),
            Err(CurrentVerdictError::Read(cause)) => return Err(transient("verdict", &cause)),
            Err(CurrentVerdictError::None | CurrentVerdictError::Invalidated(_)) => (None, false),
        };
        let checks: Vec<&CheckResult> = verdict
            .iter()
            .filter(|_| !passed)
            .flat_map(|verdict| &verdict.checks)
            .filter(|check| check.exit_kind != ExitKind::Ok)
            .collect();
        let ci = self.ports.agents.ci_receipt(run).await.map_err(ledger)?;
        let ci = ci
            .filter(|ci| {
                ci.conclusion == CiConclusion::Failure
                    && verdict
                        .as_ref()
                        .is_some_and(|verdict| verdict.composed_commit_sha == ci.head_sha)
            })
            .map(
                |ci| json!({"conclusion": "failure", "head_sha": ci.head_sha, "checks": ci.checks}),
            );
        Ok(json!({"schema_version": 1, "findings": findings, "checks": checks, "ci": ci}))
    }
}
