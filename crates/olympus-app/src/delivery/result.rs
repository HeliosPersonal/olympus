//! What a Job left behind. All of it is untrusted: it is checked again, redacted and made
//! storable before anything is written from it.

use olympus_domain::{
    agent_contract::{
        AdapterOutcome, AgentResultBody, ResultStatus, TaskEnvelope, compose_prompt,
        instructions_sha256, parse_result,
    },
    evidence::clean_text,
    redact::{Redactor, Surface},
    workflow::{roles::Role, step_result::ArtifactRef},
};
use serde_json::Value;

use super::{
    DeliverySteps,
    agent::AgentStep,
    blobs::ReadError,
    ports::{MAX_ATTEMPT_ARTIFACTS, NewQaReview, OutOfScope, StoredFinding},
    step::{Halt, ledger, transient},
    workspace::Workspace,
};
use crate::artifacts::ArtifactView;

/// What both agent images install, compiled in.
static CLI_VERSIONS: &str = include_str!("../../../../images/agent/cli-versions.json");

/// The stream does not name the version of the client, so the pinned one is recorded.
fn pinned_client_version() -> String {
    let versions: Value = serde_json::from_str(CLI_VERSIONS).unwrap_or_default();
    let version = versions["claude_code"]["version"].as_str();
    version.unwrap_or("unreported").to_owned()
}

const RESULT_NAME: &str = "agent-result.json";
const RESULT_MEDIA_TYPE: &str = "application/vnd.olympus.agent-result+json";
pub(super) const TRANSCRIPT_MEDIA_TYPE: &str = "application/x-olympus-transcript";
const BUNDLE_NAME: &str = "result.bundle";
const BUNDLE_MEDIA_TYPE: &str = "application/x-git-bundle";

const MAX_RESULT_BYTES: usize = 1 << 20;
pub(super) const MAX_TRANSCRIPT_BYTES: usize = 64 << 20;
const MAX_TRANSCRIPT_LINES: usize = 200_000;
/// The largest result bundle that is read.
const MAX_BUNDLE_BYTES: usize = 200 << 20;
const RATIONALE_CHARS: std::ops::RangeInclusive<usize> = 10..=1000;

/// The validated outputs of a Job.
pub(super) struct Produced {
    pub body: AgentResultBody,
    pub transcript: Vec<String>,
    pub bundle: Option<Vec<u8>>,
    /// The transcript and the result.
    pub artifacts: Vec<ArtifactRef>,
}

/// What of a result is stored.
pub(super) struct Report {
    pub findings: Vec<StoredFinding>,
    pub review: Option<NewQaReview>,
    pub out_of_scope: Vec<OutOfScope>,
}

/// The three kinds of output among the artifacts of an attempt.
struct Outputs<'a> {
    result: &'a ArtifactView,
    transcript: &'a ArtifactView,
    bundle: Option<&'a ArtifactView>,
}

/// Exactly one result and one transcript, at most one bundle and only from a role that
/// commits, each under its media type, no name twice and no more artifacts than the limit.
fn outputs<'a>(views: &'a [ArtifactView], transcript: &str, role: Role) -> Option<Outputs<'a>> {
    if views.len() > MAX_ATTEMPT_ARTIFACTS {
        return None;
    }
    let mut names: Vec<&str> = views.iter().map(|view| view.name.as_str()).collect();
    names.sort_unstable();
    if names.windows(2).any(|pair| pair[0] == pair[1]) {
        return None;
    }
    let named = |name: &str| views.iter().find(|view| view.name == name);
    let typed = |view: &&ArtifactView, media_type: &str| view.media_type == media_type;
    let bundle = named(BUNDLE_NAME);
    let bundle_accepted = bundle.is_none_or(|view| {
        matches!(role, Role::Developer | Role::Qa) && typed(&view, BUNDLE_MEDIA_TYPE)
    });
    Some(Outputs {
        result: named(RESULT_NAME).filter(|view| typed(view, RESULT_MEDIA_TYPE))?,
        transcript: named(transcript).filter(|view| typed(view, TRANSCRIPT_MEDIA_TYPE))?,
        bundle,
    })
    .filter(|_| bundle_accepted)
}

/// The lines of a transcript, unless there are too many. They are counted before any is copied.
pub(super) fn transcript_lines(bytes: &[u8]) -> Option<Vec<String>> {
    let lines = || bytes.split_inclusive(|byte| *byte == b'\n');
    if lines().nth(MAX_TRANSCRIPT_LINES).is_some() {
        return None;
    }
    let lines = lines()
        .map(|line| String::from_utf8_lossy(line).trim_end().to_owned())
        .collect();
    Some(lines)
}

pub(super) fn storable_text(redactor: &Redactor, text: &str) -> String {
    clean_text(&redactor.redact(Surface::Transcript, text), usize::MAX)
}

/// PostgreSQL stores no NUL, in a string or in a key.
fn cleaned(value: Value) -> Value {
    let clean = |text: &str| clean_text(text, usize::MAX);
    match value {
        Value::String(text) => Value::String(clean(&text)),
        Value::Array(items) => Value::Array(items.into_iter().map(cleaned).collect()),
        Value::Object(object) => Value::Object(
            object
                .into_iter()
                .map(|(key, item)| (clean(&key), cleaned(item)))
                .collect(),
        ),
        other => other,
    }
}

pub(super) fn storable_json(redactor: &Redactor, value: &Value) -> Value {
    cleaned(redactor.redact_json(Surface::Transcript, value))
}

fn out_of_scope(finding: &StoredFinding) -> Option<OutOfScope> {
    let text = |key: &str| finding.detail.get(key)?.as_str().map(str::to_owned);
    Some(OutOfScope {
        title: text("title")?,
        description: text("description")?,
    })
    .filter(|_| finding.kind == "out_of_scope")
}

fn review(redactor: &Redactor, data: Option<&Value>, verdict: uuid::Uuid) -> Option<NewQaReview> {
    let review = data?.get("qa_correction_review")?;
    let approved = review.get("approved")?.as_bool()?;
    let rationale = storable_text(redactor, review.get("rationale")?.as_str()?);
    RATIONALE_CHARS
        .contains(&rationale.chars().count())
        .then_some(NewQaReview {
            verdict_id: verdict,
            approved,
            rationale,
        })
}

impl DeliverySteps {
    /// The outputs of the attempt, or a block when they are not what a Job may leave.
    pub(super) async fn produced(
        &self,
        step: &AgentStep<'_>,
        envelope: &TaskEnvelope,
    ) -> Result<Produced, Halt> {
        let claim = step.claim;
        let views = self
            .ports
            .agents
            .attempt_artifacts(claim)
            .await
            .map_err(ledger)?;
        let transcript_name = format!("transcript-{}.jsonl", claim.attempt_id);
        match self
            .validated(step, envelope, &views, &transcript_name)
            .await
        {
            Ok(produced) => Ok(produced),
            Err(ReadError::Untrusted) => Err(self.block(claim, "untrusted_result").await),
            Err(cause) => Err(transient("job artifacts", &cause)),
        }
    }

    async fn validated(
        &self,
        step: &AgentStep<'_>,
        envelope: &TaskEnvelope,
        views: &[ArtifactView],
        transcript_name: &str,
    ) -> Result<Produced, ReadError> {
        let claim = step.claim;
        let outputs = outputs(views, transcript_name, step.role).ok_or(ReadError::Untrusted)?;
        let result = self
            .read_artifact(claim, outputs.result.id, MAX_RESULT_BYTES)
            .await?;
        let result = String::from_utf8(result).map_err(|_| ReadError::Untrusted)?;
        let body = parse_result(envelope, &result).map_err(|_| ReadError::Untrusted)?;
        let transcript = self
            .read_artifact(claim, outputs.transcript.id, MAX_TRANSCRIPT_BYTES)
            .await?;
        let transcript = transcript_lines(&transcript).ok_or(ReadError::Untrusted)?;
        let bundle = match outputs.bundle {
            Some(view) => Some(self.read_artifact(claim, view.id, MAX_BUNDLE_BYTES).await?),
            None => None,
        };
        let artifacts = [outputs.transcript, outputs.result]
            .map(|view| ArtifactRef {
                artifact_id: view.id,
                name: view.name.clone(),
            })
            .into();
        Ok(Produced {
            body,
            transcript,
            bundle,
            artifacts,
        })
    }

    /// The turns and the model of the attempt, from its stored transcript.
    pub(super) async fn record_client(
        &self,
        step: &AgentStep<'_>,
        envelope: &TaskEnvelope,
        produced: &Produced,
    ) -> Result<(), Halt> {
        let facts =
            self.ports
                .sources
                .transcript(&produced.transcript, &envelope.model, self.clock.now());
        let mut resolved_model = facts.resolved_model;
        resolved_model.name = storable_text(&self.redactor, &resolved_model.name);
        let outcome = AdapterOutcome {
            result: Ok(produced.body.clone()),
            usage: facts.usage,
            turns: facts.turns,
            client_version: pinned_client_version(),
            resolved_model,
            instructions_sha256: instructions_sha256(&compose_prompt(envelope)),
            transcript: Vec::new(),
            malformed_lines: facts.malformed_lines,
            elapsed_ms: 0,
        };
        self.ports
            .records
            .record_client(
                step.claim.project_id,
                step.claim.attempt_id,
                envelope.client,
                &outcome,
            )
            .await
            .map_err(|cause| transient("attempt records", &cause))
    }

    pub(super) fn report(
        &self,
        step: &AgentStep<'_>,
        workspace: &Workspace,
        body: &AgentResultBody,
    ) -> Report {
        let text = |value: &str| storable_text(&self.redactor, value);
        let findings: Vec<StoredFinding> = body
            .findings
            .iter()
            .map(|draft| StoredFinding {
                kind: text(&draft.kind),
                severity: draft.severity,
                summary: text(&draft.summary),
                responsible: draft.responsible,
                detail: storable_json(&self.redactor, &draft.detail),
            })
            .collect();
        let out_of_scope = findings.iter().filter_map(out_of_scope).collect();
        let review = workspace
            .verdict
            .as_ref()
            .filter(|_| step.role == Role::Oracle && body.status == ResultStatus::Succeeded)
            .and_then(|verdict| review(&self.redactor, body.data.as_ref(), verdict.id));
        Report {
            findings,
            review,
            out_of_scope,
        }
    }
}

/// Whether any string or key of the value holds a NUL.
pub(super) fn has_nul(value: &Value) -> bool {
    match value {
        Value::String(text) => text.contains('\0'),
        Value::Array(items) => items.iter().any(has_nul),
        Value::Object(object) => object
            .iter()
            .any(|(key, item)| key.contains('\0') || has_nul(item)),
        Value::Null | Value::Bool(_) | Value::Number(_) => false,
    }
}
