//! What a check runner reports, which report is accepted and what it decides.

use serde::{Deserialize, Serialize};

pub const MAX_RUNNER_TAIL_BYTES: usize = 65_536;
pub const STORED_TAIL_BYTES: usize = 4096;
pub const MAX_SKIPPED: usize = 1000;
pub const MAX_SKIPPED_CHARS: usize = 200;
const MAX_ENVIRONMENT_CHARS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExitKind {
    Ok,
    TestFailed,
    CompileError,
    InfraError,
    Timeout,
    MissingToolchain,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckResult {
    pub command: String,
    pub exit_kind: ExitKind,
    pub exit_code: Option<i32>,
    pub duration_ms: u64,
    pub stdout_tail: String,
    pub stderr_tail: String,
    pub skipped_tests: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckReport {
    /// The image digest of the runner, or its name.
    pub environment: String,
    pub results: Vec<CheckResult>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerdictOutcome {
    Pass,
    Fail,
    Environment,
}

impl VerdictOutcome {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Fail => "fail",
            Self::Environment => "environment",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(rename_all = "snake_case")]
pub enum ReportError {
    #[error("the report has no result")]
    Empty,
    #[error("the results are not those of the commands")]
    CommandMismatch,
    #[error("the environment is empty or too long")]
    Environment,
    #[error("an exit code contradicts its exit kind")]
    ExitCode,
    #[error("the report is over the limits")]
    TooLarge,
}

/// The first rule that the report breaks.
pub fn validate_report(commands: &[String], report: &CheckReport) -> Result<(), ReportError> {
    let results = &report.results;
    if results.is_empty() {
        return Err(ReportError::Empty);
    }
    if results.len() != commands.len()
        || results
            .iter()
            .zip(commands)
            .any(|(result, command)| result.command != *command)
    {
        return Err(ReportError::CommandMismatch);
    }
    if !(1..=MAX_ENVIRONMENT_CHARS).contains(&report.environment.chars().count()) {
        return Err(ReportError::Environment);
    }
    if results.iter().any(|result| match result.exit_kind {
        ExitKind::Ok => result.exit_code != Some(0),
        ExitKind::TestFailed | ExitKind::CompileError => result.exit_code == Some(0),
        ExitKind::InfraError | ExitKind::Timeout | ExitKind::MissingToolchain => false,
    }) {
        return Err(ReportError::ExitCode);
    }
    if results.iter().any(too_large) {
        return Err(ReportError::TooLarge);
    }
    Ok(())
}

fn too_large(result: &CheckResult) -> bool {
    result.stdout_tail.len() > MAX_RUNNER_TAIL_BYTES
        || result.stderr_tail.len() > MAX_RUNNER_TAIL_BYTES
        || result.skipped_tests.len() > MAX_SKIPPED
        || result
            .skipped_tests
            .iter()
            .any(|name| name.chars().count() > MAX_SKIPPED_CHARS)
}

/// A check that could not run says nothing about the code, so it wins over a failed one.
pub fn outcome(results: &[CheckResult]) -> VerdictOutcome {
    let any = |wanted: fn(ExitKind) -> bool| results.iter().any(|result| wanted(result.exit_kind));
    if any(|kind| {
        matches!(
            kind,
            ExitKind::InfraError | ExitKind::Timeout | ExitKind::MissingToolchain
        )
    }) {
        VerdictOutcome::Environment
    } else if any(|kind| matches!(kind, ExitKind::TestFailed | ExitKind::CompileError)) {
        VerdictOutcome::Fail
    } else {
        VerdictOutcome::Pass
    }
}

/// The last `max_bytes` of the text on a character boundary, after NUL became U+FFFD.
pub fn clean_text(text: &str, max_bytes: usize) -> String {
    let clean = text.replace('\0', "\u{FFFD}");
    let mut start = clean.len().saturating_sub(max_bytes);
    while !clean.is_char_boundary(start) {
        start += 1;
    }
    clean[start..].to_owned()
}
