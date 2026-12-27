//! The protocol between the CLI container and the sandbox container, one JSON object per line.

use serde::{Deserialize, Serialize};

use super::TaskEnvelope;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum SandboxRequest {
    Read {
        path: String,
        offset: u64,
        limit: u32,
    },
    ReadBytes {
        path: String,
        max: u64,
    },
    Grep {
        pattern: String,
        path: Option<String>,
    },
    Glob {
        pattern: String,
    },
    Write {
        path: String,
        content: String,
    },
    Edit {
        path: String,
        old: String,
        new: String,
        replace_all: bool,
    },
    Test {
        command: String,
        timeout_ms: u64,
    },
    Quiesce,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reply", rename_all = "snake_case", deny_unknown_fields)]
pub enum SandboxReply {
    Text {
        text: String,
        truncated: bool,
    },
    Bytes {
        base64: String,
    },
    Exit {
        code: Option<i32>,
        stdout: String,
        stderr: String,
        timed_out: bool,
        truncated: bool,
    },
    Done,
    Refused {
        reason: String,
    },
}

/// The MCP tools that the envelope permits.
pub fn exposed_tools(env: &TaskEnvelope) -> Vec<&'static str> {
    // Stub (agent-delivery/T15 RED).
    let _ = env;
    Vec::new()
}
