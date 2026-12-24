//! Inbox item, its kinds and the actions each kind names. No action is performed here.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::ids::{ProjectId, RunId, StepId, TaskId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InboxKind {
    HumanDecision,
    ProductionApproval,
    RollbackApproval,
    BlockedRun,
    QuotaParked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InboxAction {
    Decide,
    OpenPortalApproval,
    ResumeRun,
    ResumeNow,
    RerunStep,
    CancelRun,
}

impl InboxKind {
    pub const ALL: [InboxKind; 5] = [
        Self::HumanDecision,
        Self::ProductionApproval,
        Self::RollbackApproval,
        Self::BlockedRun,
        Self::QuotaParked,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::HumanDecision => "human_decision",
            Self::ProductionApproval => "production_approval",
            Self::RollbackApproval => "rollback_approval",
            Self::BlockedRun => "blocked_run",
            Self::QuotaParked => "quota_parked",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("unknown inbox kind")]
pub struct UnknownInboxKind;

impl std::str::FromStr for InboxKind {
    type Err = UnknownInboxKind;

    fn from_str(label: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == label)
            .ok_or(UnknownInboxKind)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InboxItem {
    pub id: String,
    pub kind: InboxKind,
    pub project_id: ProjectId,
    pub project_slug: String,
    pub task_id: TaskId,
    pub task_key: String,
    pub task_title: Option<String>,
    pub run_id: RunId,
    pub step_id: Option<StepId>,
    pub node_key: Option<String>,
    pub iteration: Option<i32>,
    pub approval_scope: Option<String>,
    pub reason: Option<String>,
    pub since: DateTime<Utc>,
    pub deadline: Option<DateTime<Utc>>,
    pub actions: Vec<InboxAction>,
    pub deep_link: String,
    pub redacted: bool,
}

impl InboxItem {
    /// The observer's view: which run waits and since when, without the decision detail.
    pub fn redact(self) -> Self {
        Self {
            task_title: None,
            step_id: None,
            node_key: None,
            iteration: None,
            approval_scope: None,
            reason: None,
            deadline: None,
            actions: Vec::new(),
            redacted: true,
            ..self
        }
    }
}

/// The actions an item permits. `reason` matters only for a blocked run.
pub fn actions_for(kind: InboxKind, reason: Option<&str>) -> Vec<InboxAction> {
    use InboxAction::{CancelRun, Decide, OpenPortalApproval, RerunStep, ResumeNow, ResumeRun};
    match kind {
        InboxKind::HumanDecision => vec![Decide],
        InboxKind::ProductionApproval | InboxKind::RollbackApproval => vec![OpenPortalApproval],
        InboxKind::QuotaParked => vec![ResumeNow, CancelRun],
        InboxKind::BlockedRun => match reason {
            Some("paused_by_owner") => vec![ResumeRun, CancelRun],
            Some("auth_expired") => vec![ResumeNow, CancelRun],
            Some("rework_limit_reached" | "step_rejected") => vec![RerunStep, CancelRun],
            _ => vec![CancelRun],
        },
    }
}

/// The portal address of one item.
pub fn deep_link(item_id: &str) -> String {
    format!("/#inbox/{item_id}")
}
