//! Pure rules of the agent delivery workflow.

/// The reason of a step rejected because the run is out of its budget. The engine keeps it as
/// the reason of the blocked run.
pub const BUDGET_EXHAUSTED: &str = "budget_exhausted";
