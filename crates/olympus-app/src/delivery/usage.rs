//! The token budget before a Job and the usage that a finished Job reports.

use olympus_domain::{
    agent_contract::TaskEnvelope, agent_jobs::AttemptOutcome, delivery::BUDGET_EXHAUSTED,
    profiles::ProfileRevision, usage::is_complete,
};
use serde_json::json;

use super::{
    DeliverySteps,
    agent::AgentStep,
    result::{MAX_TRANSCRIPT_BYTES, TRANSCRIPT_MEDIA_TYPE, storable_text, transcript_lines},
    step::{Halt, actor, transient},
};
use crate::{
    agent_jobs::ports::job_ids,
    usage::{AttemptUsage, TokenGate},
};

const MAX_MODEL_CHARS: usize = 200;

impl DeliverySteps {
    /// Blocks the step when the run has used up its tokens, before anything is paid for.
    pub(super) async fn check_token_budget(
        &self,
        step: &AgentStep<'_>,
        profile: &ProfileRevision,
    ) -> Result<(), Halt> {
        let Some(max_run_tokens) = profile.profile.budget.max_run_tokens else {
            return Ok(());
        };
        let claim = step.claim;
        let gate = self
            .ports
            .usage
            .check_run_tokens(&actor(claim), &job_ids(claim), max_run_tokens)
            .await
            .map_err(|cause| transient("usage ledger", &cause))?;
        match gate {
            TokenGate::Within => Ok(()),
            TokenGate::Exhausted { .. } => Err(self
                .block_with(claim, BUDGET_EXHAUSTED, json!({"limit": "tokens"}))
                .await),
        }
    }

    /// Stores what the transcript of a finished Job reports. A failure leaves the attempt
    /// without usage, which counts as incomplete: it never changes the step or repeats a Job.
    pub(super) async fn record_usage(
        &self,
        step: &AgentStep<'_>,
        envelope: &TaskEnvelope,
        outcome: &AttemptOutcome,
    ) {
        let attempt = step.claim.attempt_id;
        let Some(lines) = self.stored_transcript(step).await else {
            tracing::warn!(%attempt, "no usable transcript, the usage stays unknown");
            return;
        };
        let facts = self
            .ports
            .sources
            .transcript(&lines, &envelope.model, self.clock.now());
        let model = storable_text(&self.redactor, &facts.resolved_model.name);
        let usage = AttemptUsage {
            model: model.chars().take(MAX_MODEL_CHARS).collect(),
            complete: is_complete(*outcome == AttemptOutcome::Succeeded, &facts.usage),
            turn_count: u32::try_from(facts.turns.len()).unwrap_or(u32::MAX),
            usage: facts.usage,
        };
        if let Err(cause) = self.ports.usage.record(&job_ids(step.claim), &usage).await {
            tracing::warn!(%attempt, %cause, "usage not recorded");
        }
    }

    /// The lines of the one transcript of the attempt, verified as they are read.
    async fn stored_transcript(&self, step: &AgentStep<'_>) -> Option<Vec<String>> {
        let claim = step.claim;
        let views = self.ports.agents.attempt_artifacts(claim).await;
        let views = views
            .inspect_err(|cause| tracing::warn!(%cause, "job artifacts not listed"))
            .ok()?;
        let name = format!("transcript-{}.jsonl", claim.attempt_id);
        let mut named = views.iter().filter(|view| view.name == name);
        let (Some(view), None) = (named.next(), named.next()) else {
            return None;
        };
        if view.media_type != TRANSCRIPT_MEDIA_TYPE {
            return None;
        }
        let bytes = self
            .read_artifact(claim, view.id, MAX_TRANSCRIPT_BYTES)
            .await
            .inspect_err(|cause| tracing::warn!(%cause, "transcript not read"))
            .ok()?;
        transcript_lines(&bytes)
    }
}
