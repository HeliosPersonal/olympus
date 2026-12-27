//! The protocol between the CLI container and the sandbox container, one JSON object per line.

use serde::{Deserialize, Serialize};

use super::{StepMode, TaskEnvelope, ToolName};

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

/// The JSON-RPC answer of the MCP server to a message that it cannot serve.
#[derive(Debug, Serialize)]
pub struct RpcFailure {
    pub jsonrpc: &'static str,
    pub id: serde_json::Value,
    pub error: RpcError,
}

#[derive(Debug, Serialize)]
pub struct RpcError {
    pub code: i32,
    pub message: &'static str,
}

/// The MCP tools that the envelope permits.
pub fn exposed_tools(env: &TaskEnvelope) -> Vec<&'static str> {
    use ToolName::{Edit, Read, Search, Test};
    const TOOLS: [(&str, &[ToolName]); 6] = [
        ("read", &[Read]),
        ("grep", &[Read, Search]),
        ("glob", &[Read, Search]),
        ("edit", &[Edit]),
        ("write", &[Edit]),
        ("test", &[Test]),
    ];
    if env.mode == StepMode::Llm {
        return Vec::new();
    }
    TOOLS
        .into_iter()
        .filter(|(_, by)| by.iter().any(|tool| env.permitted_tools.contains(tool)))
        .map(|(name, _)| name)
        .collect()
}
