//! What an adapter reports: failure, usage, the run outcome and the client probe.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::AgentResultBody;
use crate::workflow::failure::FailureClass;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigProblem {
    UnsupportedFeature(String),
    SchemaVersion(u16),
    MissingField(&'static str),
    Invalid(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AdapterFailure {
    #[error("configuration: {0:?}")]
    Configuration(ConfigProblem),
    #[error("execution: {0}")]
    Execution(String),
    #[error("invalid output: {0}")]
    InvalidOutput(String),
    #[error("authentication expired")]
    AuthExpired,
    #[error("subscription quota exhausted")]
    QuotaExhausted { reset_at: Option<DateTime<Utc>> },
    #[error("timeout")]
    Timeout,
    #[error("turn limit reached")]
    TurnLimit,
}

impl AdapterFailure {
    pub fn failure_class(&self) -> FailureClass {
        match self {
            Self::AuthExpired => FailureClass::AuthExpired,
            Self::QuotaExhausted { .. } => FailureClass::QuotaExhausted,
            Self::Configuration(_) | Self::InvalidOutput(_) | Self::TurnLimit => {
                FailureClass::Permanent
            }
            Self::Execution(_) | Self::Timeout => FailureClass::Transient,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Configuration(_) => "configuration",
            Self::Execution(_) => "execution",
            Self::InvalidOutput(_) => "invalid_output",
            Self::AuthExpired => "auth_expired",
            Self::QuotaExhausted { .. } => "quota_exhausted",
            Self::Timeout => "timeout",
            Self::TurnLimit => "turn_limit",
        }
    }
}

/// Token usage. Missing usage is explicit, never zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Usage {
    Reported {
        input_tokens: u64,
        output_tokens: u64,
        cache_read_tokens: Option<u64>,
        cache_write_tokens: Option<u64>,
    },
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelSource {
    Stream,
    Requested,
}

impl ModelSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Stream => "stream",
            Self::Requested => "requested",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedModel {
    pub name: String,
    pub source: ModelSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnRecord {
    /// From 0.
    pub index: u32,
    pub usage: Usage,
    pub model: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AdapterOutcome {
    pub result: Result<AgentResultBody, AdapterFailure>,
    pub usage: Usage,
    pub turns: Vec<TurnRecord>,
    pub client_version: String,
    pub resolved_model: ResolvedModel,
    pub instructions_sha256: [u8; 32],
    pub transcript: Vec<String>,
    pub malformed_lines: usize,
    pub elapsed_ms: u64,
}

impl AdapterOutcome {
    /// `succeeded` or the failure label.
    pub fn label(&self) -> &'static str {
        match &self.result {
            Ok(_) => "succeeded",
            Err(failure) => failure.label(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbedModel {
    pub requested: String,
    pub available: bool,
    pub resolved: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientProbe {
    pub client_version: String,
    pub features: BTreeMap<String, bool>,
    pub models: Vec<ProbedModel>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProbeSource {
    Live,
    Replay,
}

impl ProbeSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::Replay => "replay",
        }
    }
}
