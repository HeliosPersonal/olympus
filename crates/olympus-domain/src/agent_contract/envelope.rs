//! The task envelope: everything one agent attempt is allowed to see and do.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    ids::{AttemptId, ProjectId, RunId, StepId},
    workflow::{roles::Role, step_result::ArtifactRef},
};

pub const SCHEMA_VERSION: u16 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientKind {
    ClaudeCode,
}

impl ClientKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude_code",
        }
    }
}

/// `Llm` is a tool-less step that returns schema-validated JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepMode {
    Agent,
    Llm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolName {
    Read,
    Search,
    Edit,
    Test,
}

impl ToolName {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Search => "search",
            Self::Edit => "edit",
            Self::Test => "test",
        }
    }

    /// Whether `role` may hold this tool: only developer and QA change or run code.
    pub fn is_allowed_for(&self, role: Role) -> bool {
        matches!(self, Self::Read | Self::Search) || matches!(role, Role::Developer | Role::Qa)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effort {
    Low,
    Medium,
    High,
}

impl Effort {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnvelopeBudget {
    pub max_turns: u32,
    pub max_tokens: Option<u64>,
    pub max_wall_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileRef {
    pub profile_id: Uuid,
    pub revision: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentsMd {
    pub blob_sha: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskEnvelope {
    pub schema_version: u16,
    pub envelope_id: Uuid,
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub step_id: StepId,
    pub attempt_id: AttemptId,
    pub node_key: String,
    pub iteration: i32,
    pub role: Role,
    pub mode: StepMode,
    pub source_revision: String,
    pub brief_id: Option<Uuid>,
    pub context_pack_id: Option<Uuid>,
    pub workspace_bundle: Option<ArtifactRef>,
    /// Verified checkpoint; `None` means `source_revision`.
    pub resume_sha: Option<String>,
    pub inputs: Vec<ArtifactRef>,
    pub profile: ProfileRef,
    /// `None` only when the pinned commit has no `AGENTS.md`.
    pub agents_md: Option<AgentsMd>,
    pub client: ClientKind,
    pub model: String,
    pub effort: Option<Effort>,
    /// Sent on stdin, byte for byte.
    pub instructions: String,
    pub permitted_tools: Vec<ToolName>,
    /// From the pinned context pack.
    pub test_commands: Vec<String>,
    pub budget: EnvelopeBudget,
    pub deadline: DateTime<Utc>,
    pub output_schema: Option<serde_json::Value>,
}
