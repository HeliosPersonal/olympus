//! The versioned task envelope, the result contract and the outcome of an agent run.

mod envelope;
mod outcome;
mod prompt;
mod result;
mod sandbox;
mod validate;

pub use envelope::{
    AgentsMd, ClientKind, Effort, EnvelopeBudget, ProfileRef, SCHEMA_VERSION, StepMode,
    TaskEnvelope, ToolName,
};
pub use outcome::{
    AdapterFailure, AdapterOutcome, ClientProbe, ConfigProblem, ModelSource, ProbeSource,
    ProbedModel, ResolvedModel, TurnRecord, Usage,
};
pub use prompt::{Prompt, compose_prompt, envelope_sha256, instructions_sha256};
pub use result::{
    AgentResultBody, FindingDraft, FindingSeverity, OutputError, ProducedFile, Responsible,
    ResultStatus, parse_result,
};
pub use sandbox::{RpcError, RpcFailure, SandboxReply, SandboxRequest, exposed_tools};
pub use validate::validate_envelope;
pub(crate) use validate::{has_repeats, is_model};
