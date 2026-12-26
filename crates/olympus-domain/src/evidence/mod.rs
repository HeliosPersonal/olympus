//! Pure rules of the verification of an exact Developer and QA commit pair.

mod checks;
mod job;
mod status;
mod verdict;

pub use checks::{
    CheckReport, CheckResult, ExitKind, MAX_RUNNER_TAIL_BYTES, MAX_SKIPPED, MAX_SKIPPED_CHARS,
    ReportError, STORED_TAIL_BYTES, VerdictOutcome, clean_text, outcome, validate_report,
};
pub use job::{CheckSpec, TrxResult, acceptance_gaps, classify_exit, read_trx, required_tests};
pub use status::{GitFacts, InvalidationReason, StatusFacts, VerdictStatus, verdict_status};
pub use verdict::{
    EvidenceDoc, TreeEntry, VerdictRow, check_qa_ownership, composition_message, verify_ref,
};
