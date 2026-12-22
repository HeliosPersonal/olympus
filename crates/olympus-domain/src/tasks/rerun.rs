//! Which failed steps the owner may run again, and what else a rerun must restart.

use std::collections::HashMap;

use crate::{
    domain::status::{RunStatus, StepStatus},
    workflow::graph::{EdgeKind, WorkflowGraph},
};

/// Whether every step `node` waits for has succeeded, in the latest iterations. A start node
/// waits for none.
pub fn is_unblocked(
    graph: &WorkflowGraph,
    node: &str,
    latest: &HashMap<String, StepStatus>,
) -> bool {
    graph
        .edges
        .iter()
        .filter(|edge| edge.kind == EdgeKind::Next && edge.to == node)
        .all(|edge| latest.get(&edge.from) == Some(&StepStatus::Succeeded))
}

/// Quota, auth and unsupported-semantics holds are not rerunnable.
pub fn rerun_allowed(run: RunStatus, run_reason: Option<&str>, latest_step: StepStatus) -> bool {
    let run_allows = match run {
        // A running run can still hold a second failed branch after a first rerun.
        RunStatus::Failed | RunStatus::Running => true,
        RunStatus::Blocked => {
            matches!(run_reason, Some("rework_limit_reached" | "step_rejected"))
        }
        RunStatus::Cancelling | RunStatus::Cancelled | RunStatus::Succeeded => false,
    };
    run_allows
        && matches!(
            latest_step,
            StepStatus::Failed | StepStatus::Rejected | StepStatus::Blocked
        )
}
