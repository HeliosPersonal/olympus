//! Pure rules of the agent delivery workflow: what a failed verification or CI run is, where
//! a gate sends it, and which repository settings are valid.

mod classify;
mod digest;
mod gate;
mod repository;
mod token_scan;

pub use classify::{Classification, FailureCategory, FindingLite, VerdictInput, classify};
pub use digest::ContentDigest;
pub use gate::{CiConclusion, Gate, GateDecision, GateFacts, Route, decide_gate};
pub use repository::{is_valid_ci_workflow, is_valid_repository};
pub use token_scan::holds_attempt_token;

/// The reason of a step rejected because the run is out of its budget. The engine keeps it as
/// the reason of the blocked run.
pub const BUDGET_EXHAUSTED: &str = "budget_exhausted";
