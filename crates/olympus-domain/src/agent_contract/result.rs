//! The result an agent replies with, and its validation.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{StepMode, TaskEnvelope, prompt::RESULT_SCHEMA};
use crate::artifacts::validation::{validate_media_type, validate_name};

const MAX_ERROR_CHARS: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResultStatus {
    Succeeded,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProducedFile {
    pub name: String,
    pub path: String,
    pub media_type: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingSeverity {
    Info,
    Warning,
    Blocking,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Responsible {
    Developer,
    Qa,
    Environment,
    Requirement,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FindingDraft {
    pub kind: String,
    pub severity: FindingSeverity,
    pub summary: String,
    pub responsible: Option<Responsible>,
    pub detail: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentResultBody {
    pub schema_version: u16,
    pub status: ResultStatus,
    pub summary: String,
    pub files: Vec<ProducedFile>,
    pub findings: Vec<FindingDraft>,
    pub data: Option<Value>,
}

/// Why a reply was rejected, in at most 300 characters. It never quotes a value of the reply.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct OutputError(pub String);

impl OutputError {
    fn new(message: impl std::fmt::Display) -> Self {
        Self(message.to_string().chars().take(MAX_ERROR_CHARS).collect())
    }
}

/// The message without surrounding white space and one `json` Markdown fence.
fn unfenced(message: &str) -> &str {
    let message = message.trim();
    message
        .strip_prefix("```json")
        .and_then(|rest| rest.strip_suffix("```"))
        .map_or(message, str::trim)
}

/// Draft 2020-12 also for a schema without `$schema`, which the library would read as draft 7.
pub(super) fn compile(schema: &Value) -> Option<jsonschema::Validator> {
    jsonschema::options()
        .with_draft(jsonschema::Draft::Draft202012)
        .build(schema)
        .ok()
}

/// Checks `value` without quoting it: the error names only the rule of the schema.
fn check(schema: &Value, value: &Value) -> Result<(), OutputError> {
    let validator =
        compile(schema).ok_or_else(|| OutputError::new("the output schema does not compile"))?;
    let Err(mut errors) = validator.validate(value) else {
        return Ok(());
    };
    let rule = errors.next().map(|error| error.schema_path.to_string());
    Err(OutputError::new(format!(
        "the reply breaks the schema rule `{}`",
        rule.unwrap_or_default()
    )))
}

pub fn parse_result(
    env: &TaskEnvelope,
    final_message: &str,
) -> Result<AgentResultBody, OutputError> {
    let value: Value = serde_json::from_str(unfenced(final_message))
        .map_err(|error| OutputError::new(format!("the reply is not one JSON value: {error}")))?;
    if !value.is_object() {
        return Err(OutputError::new("the reply is not a JSON object"));
    }
    if env.mode == StepMode::Llm {
        let schema = env
            .output_schema
            .as_ref()
            .ok_or_else(|| OutputError::new("the envelope has no output schema"))?;
        check(schema, &value)?;
        return Ok(AgentResultBody {
            schema_version: super::SCHEMA_VERSION,
            status: ResultStatus::Succeeded,
            summary: "llm step".to_owned(),
            files: Vec::new(),
            findings: Vec::new(),
            data: Some(value),
        });
    }
    let schema: Value =
        serde_json::from_str(RESULT_SCHEMA).expect("the embedded result schema is JSON");
    check(&schema, &value)?;
    let body: AgentResultBody = serde_json::from_value(value)
        .map_err(|_| OutputError::new("the reply does not fit the result type"))?;
    for file in &body.files {
        let inside = !file.path.starts_with('/')
            && !file.path.is_empty()
            && file.path.split('/').all(|part| part != "..");
        if !inside {
            return Err(OutputError::new(
                "a file path is not relative to the workspace",
            ));
        }
        validate_name(&file.name).map_err(OutputError::new)?;
        validate_media_type(&file.media_type).map_err(OutputError::new)?;
    }
    Ok(body)
}
