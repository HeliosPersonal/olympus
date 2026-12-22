//! The prompt an adapter sends and the digests that identify what an attempt was given.

use sha2::{Digest, Sha256};

use super::{StepMode, TaskEnvelope};

pub(super) const RESULT_SCHEMA: &str = include_str!("schemas/agent_result.v1.json");

const SENTENCE: &str =
    "Reply with exactly one JSON object that matches this JSON Schema and nothing else.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    pub system: String,
    pub user: String,
}

pub fn compose_prompt(env: &TaskEnvelope) -> Prompt {
    let agents = env
        .agents_md
        .as_ref()
        .map(|agents| format!("{}\n\n", agents.content))
        .unwrap_or_default();
    let schema = match (env.mode, &env.output_schema) {
        (StepMode::Agent, _) => RESULT_SCHEMA.to_owned(),
        (StepMode::Llm, Some(schema)) => schema.to_string(),
        // Rejected by `validate_envelope` before a prompt is composed.
        (StepMode::Llm, None) => "{}".to_owned(),
    };
    Prompt {
        system: format!("{agents}{SENTENCE}\n{schema}"),
        user: env.instructions.clone(),
    }
}

/// SHA-256 of the system bytes, one `0x00` and the user bytes.
pub fn instructions_sha256(prompt: &Prompt) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(prompt.system.as_bytes());
    hasher.update([0]);
    hasher.update(prompt.user.as_bytes());
    hasher.finalize().into()
}

/// SHA-256 of the serialized envelope.
pub fn envelope_sha256(env: &TaskEnvelope) -> [u8; 32] {
    let bytes = serde_json::to_vec(env).expect("an envelope holds only JSON values");
    Sha256::digest(bytes).into()
}
