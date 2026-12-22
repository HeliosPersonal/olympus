//! What the owner has asked of a task, stored on the task.

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskLifecycle {
    Draft,
    Queued,
    Started,
    Cancelled,
}

const TRANSITIONS: &[(TaskLifecycle, TaskLifecycle)] = &[
    (TaskLifecycle::Draft, TaskLifecycle::Queued),
    (TaskLifecycle::Draft, TaskLifecycle::Cancelled),
    (TaskLifecycle::Queued, TaskLifecycle::Started),
    (TaskLifecycle::Queued, TaskLifecycle::Cancelled),
    (TaskLifecycle::Started, TaskLifecycle::Cancelled),
];

pub fn can_transition_task(from: TaskLifecycle, to: TaskLifecycle) -> bool {
    TRANSITIONS.contains(&(from, to))
}

/// Whether the owner may queue the task, or queue it again.
pub fn is_queueable(lifecycle: TaskLifecycle) -> bool {
    lifecycle == TaskLifecycle::Queued || can_transition_task(lifecycle, TaskLifecycle::Queued)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("invalid task lifecycle")]
pub struct ParseLifecycleError;

impl TaskLifecycle {
    pub fn as_db_str(&self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Queued => "queued",
            Self::Started => "started",
            Self::Cancelled => "cancelled",
        }
    }
}

impl std::str::FromStr for TaskLifecycle {
    type Err = ParseLifecycleError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "draft" => Ok(Self::Draft),
            "queued" => Ok(Self::Queued),
            "started" => Ok(Self::Started),
            "cancelled" => Ok(Self::Cancelled),
            _ => Err(ParseLifecycleError),
        }
    }
}
