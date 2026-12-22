use crate::ids::SignalId;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalKind {
    Approval,
    Callback,
}
#[derive(Debug, PartialEq, Eq)]
pub enum SignalOutcome {
    Recorded { signal_id: SignalId, consumed: bool },
    Duplicate { signal_id: SignalId },
    AlreadySettled,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RejectReason {
    SourceNotPermitted,
    UnknownRun,
    ForeignProject,
    UnknownNode,
    WrongNodeKind,
    UnknownCorrelation,
}
