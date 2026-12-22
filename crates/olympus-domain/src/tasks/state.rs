//! Task business state, derived from the lifecycle and the latest run.

use super::TaskLifecycle;
use crate::domain::status::RunStatus;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    Draft,
    Backlog,
    Running,
    Blocked,
    ReadyForRelease,
    Done,
    Cancelled,
}

pub fn derive(
    lifecycle: TaskLifecycle,
    latest_run: Option<RunStatus>,
    awaiting_production_approval: bool,
) -> TaskState {
    let draft = lifecycle == TaskLifecycle::Draft;
    if lifecycle == TaskLifecycle::Cancelled {
        return TaskState::Cancelled;
    }
    match latest_run {
        None if draft => TaskState::Draft,
        Some(RunStatus::Cancelling | RunStatus::Cancelled) if draft => TaskState::Draft,
        None | Some(RunStatus::Cancelled) => TaskState::Backlog,
        Some(RunStatus::Running) if awaiting_production_approval => TaskState::ReadyForRelease,
        Some(RunStatus::Running | RunStatus::Cancelling) => TaskState::Running,
        Some(RunStatus::Blocked | RunStatus::Failed) => TaskState::Blocked,
        Some(RunStatus::Succeeded) => TaskState::Done,
    }
}

/// Whether an explicit start may add a run.
pub fn is_startable(lifecycle: TaskLifecycle, latest_run: Option<RunStatus>) -> bool {
    matches!(lifecycle, TaskLifecycle::Queued | TaskLifecycle::Started)
        && matches!(latest_run, None | Some(RunStatus::Cancelled))
}
