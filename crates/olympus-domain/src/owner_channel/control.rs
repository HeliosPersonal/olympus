//! The actions of the owner's buttons and the outcomes of the run controls.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::{Notice, NoticeKind};
use crate::{
    domain::status::RunStatus,
    ids::{RunId, StepId},
    inbox::InboxKind,
};

/// How long a button stays usable.
pub const ACTION_TTL_SECS: i64 = 86_400;
/// How long a confirmation button stays usable.
pub const CONFIRM_TTL_SECS: i64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BotActionKind {
    PauseRun,
    CancelRunAsk,
    CancelRun,
    Dismiss,
    ResumeRun,
    RerunStep,
}

impl BotActionKind {
    /// The value of `bot_action.action`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PauseRun => "pause_run",
            Self::CancelRunAsk => "cancel_run_ask",
            Self::CancelRun => "cancel_run",
            Self::Dismiss => "dismiss",
            Self::ResumeRun => "resume_run",
            Self::RerunStep => "rerun_step",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        [
            Self::PauseRun,
            Self::CancelRunAsk,
            Self::CancelRun,
            Self::Dismiss,
            Self::ResumeRun,
            Self::RerunStep,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == name)
    }
}

/// What a button acts on; `bot_action.target`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    #[serde(rename = "run_id")]
    Run(RunId),
    #[serde(rename = "step_id")]
    Step(StepId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PauseOutcome {
    Paused,
    AlreadyPaused,
    NotRunning(RunStatus),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResumeOutcome {
    Resumed { readied: Vec<StepId> },
    NotPaused(RunStatus),
    HeldAgain(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PauseAllOutcome {
    Paused { previous: i32 },
    AlreadyPaused,
    CapAlreadyZero,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResumeAllOutcome {
    Resumed { restored: i32 },
    NotPausedByBot { cap: i32 },
}

/// The latest owner or system change of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunChange {
    pub by_owner: bool,
    pub channel: String,
    pub at: DateTime<Utc>,
}

/// One action from Telegram that steered a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SteeringEvent {
    pub at: DateTime<Utc>,
    pub action: String,
    pub update_id: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetryOutcome {
    Started,
    NotRetryable,
}

/// The buttons a run offers in its state, in the order they are shown.
pub fn run_button_kinds(status: RunStatus, reason: Option<&str>) -> Vec<BotActionKind> {
    use BotActionKind::{CancelRunAsk, PauseRun, RerunStep, ResumeRun};
    match (status, reason) {
        (RunStatus::Running, _) => vec![PauseRun, CancelRunAsk],
        (RunStatus::Blocked, Some("paused_by_owner")) => vec![ResumeRun, CancelRunAsk],
        (RunStatus::Blocked, Some("rework_limit_reached" | "step_rejected")) => {
            vec![RerunStep, CancelRunAsk]
        }
        _ => vec![CancelRunAsk],
    }
}

/// Whether a notification is about a run that its buttons can steer.
pub fn has_run_buttons(notice: &Notice) -> bool {
    match notice.kind {
        NoticeKind::RunBlocked | NoticeKind::QuotaParked => true,
        NoticeKind::Reminder => matches!(
            notice.inbox_kind,
            Some(InboxKind::BlockedRun | InboxKind::QuotaParked)
        ),
        _ => false,
    }
}
