//! The task envelope of an agent step: the profile, the inputs and what each role must answer.

use chrono::TimeDelta;
use olympus_domain::{
    agent_contract::{EnvelopeBudget, ProfileRef, SCHEMA_VERSION, StepMode, TaskEnvelope},
    profiles::ProfileRevision,
    workflow::{
        context_pack::{ContextPackDoc, MAX_DOCUMENT_BYTES},
        roles::Role,
        step_result::ArtifactRef,
    },
};

use super::{
    DeliverySteps,
    agent::{AgentStep, Documents},
    step::{Halt, transient},
    workspace::Workspace,
};

const BUNDLE_MEDIA_TYPE: &str = "application/x-git-bundle";

/// What every role is told after the instructions of its profile.
fn role_paragraph(role: Role) -> &'static str {
    match role {
        Role::Explorer => {
            "Your input file is task.json, the task and the source revision. Change no file. \
             Return in `data` a context pack: schema_version 1, source_revision, files (path, \
             start_line, end_line, why), conventions (text, source_path, line), test_commands, \
             decisions, prior_findings and similar_tasks."
        }
        Role::Analyst => {
            "Your input files are task.json, the task with its context_pack_id, and the context \
             pack. Change no file. Return in `data` a brief: schema_version 1, task_id, \
             task_revision, context_pack_id, criteria (id, text), cases (id, criterion_ids, \
             description, expected) and interfaces (path, symbol, kind, signature)."
        }
        Role::Developer => {
            "Your input files are the analyst brief, the context pack and, after a rework, \
             findings.json with what has to be fixed. Implement the brief and do not change the \
             acceptance checks of QA. Report work that is not part of the task as a finding of \
             kind `out_of_scope` with detail title and description, and a needed change of the \
             criteria as a finding of kind `scope_change_requested`."
        }
        Role::Qa => {
            "Your input files are the analyst brief, the context pack and, after a rework, \
             findings.json with what has to be fixed. Write the acceptance checks of the brief \
             and change no implementation. Report work that is not part of the task as a finding \
             of kind `out_of_scope` with detail title and description, and a needed change of the \
             criteria as a finding of kind `scope_change_requested`."
        }
        Role::Oracle => {
            "Your input files are the analyst brief, the context pack and the evidence of the \
             verification. Review the composed commit and change no file. Set `responsible` on \
             every blocking finding. When one is `qa`, add `data.qa_correction_review` with \
             `approved` (true or false) and `rationale` (10 to 1000 characters)."
        }
    }
}

impl DeliverySteps {
    pub(super) async fn envelope(
        &self,
        step: &AgentStep<'_>,
        revision: &ProfileRevision,
        documents: &Documents,
        workspace: &mut Workspace,
        inputs: Vec<ArtifactRef>,
    ) -> Result<TaskEnvelope, Halt> {
        let (claim, profile) = (step.claim, &revision.profile);
        let bundle = self
            .store_input(
                claim,
                "workspace.bundle",
                BUNDLE_MEDIA_TYPE,
                std::mem::take(&mut workspace.bundle),
            )
            .await
            .map_err(|cause| transient("workspace bundle", &cause))?;
        let (_, instructions) = self.ports.sources.repo(&step.facts.project_slug);
        let agents_md = instructions
            .agents_md(&step.facts.source_revision)
            .await
            .map_err(|cause| transient("repository instructions", &cause))?;
        let test_commands = match step.role {
            Role::Developer | Role::Qa | Role::Oracle => {
                self.test_commands(step, documents).await?
            }
            Role::Explorer | Role::Analyst => Vec::new(),
        };
        let wall = i64::try_from(profile.budget.max_wall_ms)
            .ok()
            .and_then(TimeDelta::try_milliseconds)
            .unwrap_or(TimeDelta::zero());
        Ok(TaskEnvelope {
            schema_version: SCHEMA_VERSION,
            envelope_id: claim.attempt_id.as_uuid(),
            project_id: claim.project_id,
            run_id: claim.run_id,
            step_id: claim.step_id,
            attempt_id: claim.attempt_id,
            node_key: claim.node_key.clone(),
            iteration: claim.iteration,
            role: step.role,
            mode: StepMode::Agent,
            source_revision: step.facts.source_revision.clone(),
            brief_id: documents.brief.as_ref().map(|brief| brief.id),
            context_pack_id: documents.pack.as_ref().map(|pack| pack.id),
            workspace_bundle: Some(bundle),
            resume_sha: workspace.resume_sha.clone(),
            inputs,
            profile: ProfileRef {
                profile_id: revision.id,
                revision: revision.revision,
            },
            agents_md,
            client: profile.client,
            model: profile.model.clone(),
            effort: profile.effort,
            instructions: format!("{}\n\n{}", profile.instructions, role_paragraph(step.role)),
            permitted_tools: profile.tools.clone(),
            test_commands,
            budget: EnvelopeBudget {
                max_turns: profile.budget.max_turns,
                max_tokens: profile.budget.max_tokens,
                max_wall_ms: profile.budget.max_wall_ms,
            },
            deadline: self.clock.now() + wall,
            output_schema: None,
        })
    }

    /// The test commands of the pinned context pack.
    async fn test_commands(
        &self,
        step: &AgentStep<'_>,
        documents: &Documents,
    ) -> Result<Vec<String>, Halt> {
        let unreadable = |cause: &dyn std::fmt::Display| transient("context pack", cause);
        let pack = documents
            .pack
            .as_ref()
            .ok_or_else(|| unreadable(&"not pinned"))?;
        let bytes = self
            .read_artifact(step.claim, pack.artifact_id, MAX_DOCUMENT_BYTES)
            .await
            .map_err(|cause| unreadable(&cause))?;
        let doc: ContextPackDoc =
            serde_json::from_slice(&bytes).map_err(|cause| unreadable(&cause))?;
        Ok(doc.test_commands)
    }
}
