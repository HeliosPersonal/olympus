#[derive(Debug, thiserror::Error)]
pub enum CommitError {
    #[error("receipt conflicts with prior result")]
    Conflict,
    #[error("invalid result: {0}")]
    InvalidResult(String),
    #[error("database: {0}")]
    Database(#[from] sqlx::Error),
    #[error("step lock contention exceeded retry limit")]
    LockContended,
    #[error("injected failure")]
    Injected,
}
impl From<olympus_domain::workflow::settlement::InvalidStepResult> for CommitError {
    fn from(value: olympus_domain::workflow::settlement::InvalidStepResult) -> Self {
        use olympus_domain::workflow::settlement::InvalidStepResult;
        Self::InvalidResult(
            match value {
                InvalidStepResult::GateRequiresVerdict => "gate requires a gate verdict",
                InvalidStepResult::VerdictRequiresGate => "gate verdict requires a gate node",
            }
            .into(),
        )
    }
}
