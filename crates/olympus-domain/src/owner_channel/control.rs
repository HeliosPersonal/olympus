//! The actions of the owner's buttons and the outcomes of the run controls.

use serde::{Deserialize, Serialize};

use crate::{
    domain::status::RunStatus,
    ids::{RunId, StepId},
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
}

impl BotActionKind {
    /// The value of `bot_action.action`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PauseRun => "pause_run",
            Self::CancelRunAsk => "cancel_run_ask",
            Self::CancelRun => "cancel_run",
            Self::Dismiss => "dismiss",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        [
            Self::PauseRun,
            Self::CancelRunAsk,
            Self::CancelRun,
            Self::Dismiss,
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
