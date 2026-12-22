//! Which failed steps the owner may run again.

use crate::domain::status::{RunStatus, StepStatus};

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
