//! The rules a task envelope must satisfy before an agent may run it.

use chrono::{DateTime, Utc};

use super::{ConfigProblem, SCHEMA_VERSION, StepMode, TaskEnvelope, ToolName, result::compile};
use crate::workflow::roles::Role;

const MAX_TEXT_BYTES: usize = 200_000;
const MAX_MODEL_CHARS: usize = 100;
const MAX_COMMANDS: usize = 20;
const MAX_COMMAND_CHARS: usize = 500;

fn is_sha(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(crate) fn is_model(model: &str) -> bool {
    !model.is_empty() && model.chars().count() <= MAX_MODEL_CHARS && !model.starts_with('-')
}

pub(crate) fn has_repeats(tools: &[ToolName]) -> bool {
    tools
        .iter()
        .enumerate()
        .any(|(index, tool)| tools[..index].contains(tool))
}

/// A command becomes one `Bash(<command>)` rule, so it must not widen or end the rule.
fn is_command(command: &str) -> bool {
    !command.is_empty()
        && command.chars().count() <= MAX_COMMAND_CHARS
        && !command.contains(['*', '(', ')', '\n', '\r'])
}

/// Every violation of the envelope, not only the first.
pub fn validate_envelope(env: &TaskEnvelope, now: DateTime<Utc>) -> Result<(), Vec<ConfigProblem>> {
    use ConfigProblem::{Invalid, MissingField};
    let mut problems = Vec::new();
    let mut require = |ok: bool, problem: ConfigProblem| {
        if !ok {
            problems.push(problem);
        }
    };
    require(
        env.schema_version == SCHEMA_VERSION,
        ConfigProblem::SchemaVersion(env.schema_version),
    );
    require(is_sha(&env.source_revision), Invalid("source_revision"));
    require(
        env.resume_sha.as_deref().is_none_or(is_sha),
        Invalid("resume_sha"),
    );
    require(
        !env.instructions.is_empty() && env.instructions.len() <= MAX_TEXT_BYTES,
        Invalid("instructions"),
    );
    require(env.deadline > now, Invalid("deadline"));
    require(
        (1..=200).contains(&env.budget.max_turns),
        Invalid("max_turns"),
    );
    require(
        (60_000..=7_200_000).contains(&env.budget.max_wall_ms),
        Invalid("max_wall_ms"),
    );
    require(is_model(&env.model), Invalid("model"));
    require(
        env.agents_md.as_ref().is_none_or(|agents| {
            is_sha(&agents.blob_sha) && agents.content.len() <= MAX_TEXT_BYTES
        }),
        Invalid("agents_md"),
    );
    require(
        env.test_commands.len() <= MAX_COMMANDS && env.test_commands.iter().all(|c| is_command(c)),
        Invalid("test_commands"),
    );
    let tools = &env.permitted_tools;
    let bundled = matches!(env.role, Role::Developer | Role::Qa);
    match env.mode {
        StepMode::Agent => {
            require(!tools.is_empty(), MissingField("permitted_tools"));
            require(
                !has_repeats(tools) && tools.iter().all(|t| t.is_allowed_for(env.role)),
                Invalid("permitted_tools"),
            );
            require(
                !tools.contains(&ToolName::Test) || !env.test_commands.is_empty(),
                MissingField("test_commands"),
            );
            require(
                !bundled || env.workspace_bundle.is_some(),
                MissingField("workspace_bundle"),
            );
            require(env.output_schema.is_none(), Invalid("output_schema"));
            if bundled || env.role == Role::Oracle {
                require(env.brief_id.is_some(), MissingField("brief_id"));
                require(
                    env.context_pack_id.is_some(),
                    MissingField("context_pack_id"),
                );
            }
        }
        StepMode::Llm => {
            require(tools.is_empty(), Invalid("permitted_tools"));
            require(env.workspace_bundle.is_none(), Invalid("workspace_bundle"));
            match &env.output_schema {
                None => require(false, MissingField("output_schema")),
                Some(schema) => require(
                    schema.is_object() && compile(schema).is_some(),
                    Invalid("output_schema"),
                ),
            }
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}
