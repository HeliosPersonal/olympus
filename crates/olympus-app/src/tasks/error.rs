//! Refusals and failures of the task operations.

use olympus_domain::ids::RunId;

use crate::{
    execution::AdapterError,
    runs::{FieldError, StartRunError},
};

#[derive(Debug, thiserror::Error)]
pub enum TaskError {
    #[error("validation")]
    Validation(Vec<FieldError>),
    #[error("brief incomplete")]
    BriefIncomplete,
    #[error("project not found")]
    ProjectNotFound,
    #[error("task not found")]
    TaskNotFound,
    #[error("run not found")]
    RunNotFound,
    #[error("run already terminal")]
    AlreadyTerminal,
    #[error("task cancelled")]
    TaskCancelled,
    #[error("stale task revision")]
    StaleRevision { current: i32 },
    /// The task or its latest run is in the named state, which refuses the operation.
    #[error("invalid state: {0}")]
    InvalidState(&'static str),
    #[error("a run of the task is live")]
    RunActive { run_id: RunId },
    #[error("step cannot be rerun")]
    NotRerunnable,
    /// The free-text intake refuses the request in its current state, or a key was reused.
    #[error("intake conflict")]
    IntakeConflict,
    #[error("invalid reason")]
    InvalidReason,
    #[error(transparent)]
    Start(StartRunError),
    /// The message is the adapter error's own.
    #[error(transparent)]
    Other(AdapterError),
}
