//! Runs one envelope: validate, run the client, redact, store, report spans.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Arc,
};

use olympus_domain::{
    agent_contract::{
        AdapterFailure, AdapterOutcome, AgentResultBody, ConfigProblem, FindingDraft, ModelSource,
        ProducedFile, TaskEnvelope, Usage, validate_envelope,
    },
    clock::SharedClock,
    redact::{Redactor, Surface},
    workflow::step_result::ArtifactRef,
};

use super::ports::{
    AgentClient, ArtifactSinkError, AttemptArtifacts, AttemptSpan, SpanSink, SpanValue, TurnSpan,
    WorkspaceError, WorkspaceFiles,
};

const TRANSCRIPT_MEDIA_TYPE: &str = "application/x-olympus-transcript";
const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;
const MAX_PRODUCED_FILES: usize = 32;
/// Of all the produced files of a result together.
const MAX_PRODUCED_BYTES: usize = 64 * 1024 * 1024;
/// Names and media types under which the runtime stores its own artifacts.
const RESERVED_NAMES: [&str; 2] = ["result.bundle", "agent-result.json"];
const RESERVED_MEDIA_TYPES: [&str; 2] = ["application/x-git-bundle", TRANSCRIPT_MEDIA_TYPE];

pub struct ExecutionPorts {
    pub client: Arc<dyn AgentClient>,
    pub redactor: Redactor,
    pub spans: Arc<dyn SpanSink>,
    pub artifacts: Arc<dyn AttemptArtifacts>,
    pub files: Arc<dyn WorkspaceFiles>,
    pub clock: SharedClock,
}

#[derive(Debug)]
pub struct AttemptReport {
    pub outcome: AdapterOutcome,
    pub transcript: ArtifactRef,
    pub files: Vec<ArtifactRef>,
}

#[derive(Debug, thiserror::Error)]
pub enum ExecuteError {
    #[error("invalid envelope: {0:?}")]
    Invalid(Vec<ConfigProblem>),
    #[error(transparent)]
    Artifacts(ArtifactSinkError),
}

pub async fn execute_envelope(
    ports: &ExecutionPorts,
    env: &TaskEnvelope,
    workdir: &Path,
) -> Result<AttemptReport, ExecuteError> {
    validate_envelope(env, ports.clock.now()).map_err(ExecuteError::Invalid)?;
    let mut outcome = ports.client.run(env, workdir).await;

    let produced = match &outcome.result {
        Ok(body) => read_files(ports, &body.files, workdir).await,
        Err(_) => Ok(Vec::new()),
    };
    let produced = produced.unwrap_or_else(|error| {
        outcome.result = Err(AdapterFailure::InvalidOutput(error.to_string()));
        Vec::new()
    });
    // From here on this process writes and returns nothing unredacted. A test command can read
    // the attempt token and upload past this, so readers treat every artifact as untrusted.
    redact_outcome(&ports.redactor, &mut outcome);

    let transcript: String = outcome
        .transcript
        .iter()
        .map(|line| format!("{line}\n"))
        .collect();
    let transcript = ports
        .artifacts
        .put(
            &format!("transcript-{}.jsonl", env.attempt_id),
            TRANSCRIPT_MEDIA_TYPE,
            transcript.into_bytes(),
        )
        .await
        .map_err(ExecuteError::Artifacts)?;
    let mut files = Vec::new();
    for (file, bytes) in produced {
        let text = |text: &str| ports.redactor.redact(Surface::Transcript, text);
        let bytes = match String::from_utf8(bytes) {
            Ok(content) => text(&content).into_bytes(),
            Err(binary) => binary.into_bytes(),
        };
        let stored = ports
            .artifacts
            .put(&text(&file.name), &file.media_type, bytes)
            .await
            .map_err(ExecuteError::Artifacts)?;
        files.push(stored);
    }
    emit_spans(ports, env, &outcome);
    Ok(AttemptReport {
        outcome,
        transcript,
        files,
    })
}

/// Why the produced files cannot be stored.
#[derive(Debug, thiserror::Error)]
enum Unusable {
    #[error(transparent)]
    Unreadable(#[from] WorkspaceError),
    #[error("a binary produced file holds a secret")]
    Secret,
    #[error("a produced file name repeats or is reserved, or its media type is reserved")]
    Name,
    #[error("the produced files are too many or too large")]
    TooLarge,
}

/// Whether a produced file poses as an artifact of the runtime or hides another one.
fn takes_a_name(listed: &[ProducedFile]) -> bool {
    let mut names = BTreeSet::new();
    listed.iter().any(|file| {
        let name = file.name.as_str();
        let media_type = file.media_type.as_str();
        !names.insert(name)
            || RESERVED_NAMES.contains(&name)
            || (name.starts_with("transcript-") && name.ends_with(".jsonl"))
            || RESERVED_MEDIA_TYPES.contains(&media_type)
            || media_type.starts_with("application/vnd.olympus.")
    })
}

/// Every listed file, or why the result is not usable. Paths are the unredacted ones.
async fn read_files(
    ports: &ExecutionPorts,
    listed: &[ProducedFile],
    workdir: &Path,
) -> Result<Vec<(ProducedFile, Vec<u8>)>, Unusable> {
    if takes_a_name(listed) {
        return Err(Unusable::Name);
    }
    if listed.len() > MAX_PRODUCED_FILES {
        return Err(Unusable::TooLarge);
    }
    let mut produced = Vec::new();
    let mut total = 0;
    for file in listed {
        let bytes = ports
            .files
            .read(workdir, &file.path, MAX_FILE_BYTES)
            .await?;
        total += bytes.len();
        if total > MAX_PRODUCED_BYTES {
            return Err(Unusable::TooLarge);
        }
        // Text is redacted before it is stored; other bytes cannot be, so they are refused.
        if std::str::from_utf8(&bytes).is_err() && ports.redactor.registry.found_in(&bytes) {
            return Err(Unusable::Secret);
        }
        produced.push((file.clone(), bytes));
    }
    Ok(produced)
}

fn redact_outcome(redactor: &Redactor, outcome: &mut AdapterOutcome) {
    let text = |value: &mut String| *value = redactor.redact(Surface::Transcript, value);
    outcome.transcript.iter_mut().for_each(text);
    text(&mut outcome.client_version);
    text(&mut outcome.resolved_model.name);
    for turn in &mut outcome.turns {
        turn.model.iter_mut().for_each(text);
    }
    match &mut outcome.result {
        Ok(body) => redact_body(redactor, body),
        Err(
            AdapterFailure::Execution(message)
            | AdapterFailure::InvalidOutput(message)
            | AdapterFailure::Configuration(ConfigProblem::UnsupportedFeature(message)),
        ) => text(message),
        Err(_) => {}
    }
}

/// Field by field, so that a secret that equals a key name cannot break the shape.
fn redact_body(redactor: &Redactor, body: &mut AgentResultBody) {
    let text = |value: &mut String| *value = redactor.redact(Surface::Transcript, value);
    let json = |value: &mut serde_json::Value| {
        *value = redactor.redact_json(Surface::Transcript, value);
    };
    text(&mut body.summary);
    for ProducedFile {
        name,
        path,
        media_type,
    } in &mut body.files
    {
        text(name);
        text(path);
        text(media_type);
    }
    for FindingDraft {
        kind,
        summary,
        detail,
        ..
    } in &mut body.findings
    {
        text(kind);
        text(summary);
        json(detail);
    }
    body.data.iter_mut().for_each(json);
}

fn emit_spans(ports: &ExecutionPorts, env: &TaskEnvelope, outcome: &AdapterOutcome) {
    let text = |value: &str| SpanValue::Str(ports.redactor.redact(Surface::Span, value));
    let number = |value: u64| SpanValue::Int(i64::try_from(value).unwrap_or(i64::MAX));
    let model = ports.redactor.redact(Surface::Span, &env.model);
    let ids = [
        ("olympus.attempt_id", text(&env.attempt_id.to_string())),
        ("olympus.run_id", text(&env.run_id.to_string())),
    ];
    for turn in &outcome.turns {
        let mut attributes = BTreeMap::from(ids.clone());
        attributes.insert("gen_ai.operation.name", text("chat"));
        attributes.insert("gen_ai.system", text("anthropic"));
        attributes.insert("gen_ai.request.model", text(&env.model));
        if outcome.resolved_model.source == ModelSource::Stream {
            let response = turn.model.as_deref();
            attributes.insert(
                "gen_ai.response.model",
                text(response.unwrap_or(&outcome.resolved_model.name)),
            );
        }
        if let Usage::Reported {
            input_tokens,
            output_tokens,
            ..
        } = turn.usage
        {
            attributes.insert("gen_ai.usage.input_tokens", number(input_tokens));
            attributes.insert("gen_ai.usage.output_tokens", number(output_tokens));
        }
        attributes.insert("olympus.role", text(env.role.as_str()));
        attributes.insert("olympus.turn.index", number(turn.index.into()));
        ports.spans.turn(TurnSpan {
            name: format!("chat {model}"),
            attributes,
        });
    }
    let mut attributes = BTreeMap::from(ids);
    attributes.insert("olympus.client_version", text(&outcome.client_version));
    attributes.insert(
        "olympus.profile_revision",
        SpanValue::Int(env.profile.revision.into()),
    );
    attributes.insert("olympus.outcome", text(outcome.label()));
    ports.spans.attempt(AttemptSpan {
        name: "olympus.attempt".to_owned(),
        attributes,
    });
}
