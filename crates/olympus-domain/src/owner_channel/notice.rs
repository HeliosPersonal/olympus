//! Owner notifications and the reports of their delivery.

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    ids::{ProjectId, RunId},
    inbox::InboxKind,
};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[serde(transparent)]
pub struct OutboxId(pub Uuid);

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum NoticeKind {
    DecisionNeeded,
    ProductionDecision,
    RollbackDecision,
    RunBlocked,
    QuotaParked,
    RunFailed,
    TaskFinished,
    CiFailed,
    PullRequestOpened,
    DecisionResolved,
    Incident,
    Reminder,
    Digest,
}

impl NoticeKind {
    /// The value of `outbox.kind`.
    pub fn as_str(self) -> &'static str {
        match self {
            NoticeKind::DecisionNeeded => "decision_needed",
            NoticeKind::ProductionDecision => "production_decision",
            NoticeKind::RollbackDecision => "rollback_decision",
            NoticeKind::RunBlocked => "run_blocked",
            NoticeKind::QuotaParked => "quota_parked",
            NoticeKind::RunFailed => "run_failed",
            NoticeKind::TaskFinished => "task_finished",
            NoticeKind::CiFailed => "ci_failed",
            NoticeKind::PullRequestOpened => "pull_request_opened",
            NoticeKind::DecisionResolved => "decision_resolved",
            NoticeKind::Incident => "incident",
            NoticeKind::Reminder => "reminder",
            NoticeKind::Digest => "digest",
        }
    }
}

/// The `outbox.payload` JSON.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Notice {
    pub kind: NoticeKind,
    /// `None` only for an incident, as are `run_id` and `task_key`.
    pub project_id: Option<ProjectId>,
    pub run_id: Option<RunId>,
    pub task_key: Option<String>,
    pub task_title: Option<String>,
    pub reason: Option<String>,
    pub item_id: Option<String>,
    pub resume_at: Option<DateTime<Utc>>,
    pub pr_number: Option<i32>,
    pub title: Option<String>,
    pub outcome: Option<String>,
    pub actor: Option<String>,
    pub channel: Option<String>,
    pub at: Option<DateTime<Utc>>,
    /// Only a reminder has it.
    pub inbox_kind: Option<InboxKind>,
    /// Only a digest has it.
    pub digest: Option<DigestPage>,
}

/// One message of the daily digest.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct DigestPage {
    pub date: NaiveDate,
    /// From 1.
    pub page: u32,
    pub pages: u32,
    pub bot_actions: u32,
    pub usage_usd_micros: Option<u64>,
    pub finished: u32,
    pub parked: u32,
    pub blocked: u32,
    pub pending: u32,
    pub lines: Vec<String>,
}

impl Notice {
    /// A notice of `kind` with every other field empty.
    pub fn new(kind: NoticeKind) -> Self {
        Notice {
            kind,
            project_id: None,
            run_id: None,
            task_key: None,
            task_title: None,
            reason: None,
            item_id: None,
            resume_at: None,
            pr_number: None,
            title: None,
            outcome: None,
            actor: None,
            channel: None,
            at: None,
            inbox_kind: None,
            digest: None,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum DeliveryResult {
    Delivered {
        sent: Vec<SentRef>,
    },
    Retry {
        retry_after_s: u64,
    },
    BlockedByUser,
    /// `error` is at most 200 characters.
    Failed {
        error: String,
    },
}

/// The Telegram message that one `Send` operation produced.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub struct SentRef {
    pub op_index: u32,
    pub chat_id: i64,
    pub message_id: i64,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct ChannelChange {
    pub state: ChannelHealth,
    pub reason: Option<ChannelReason>,
    /// At most 200 characters.
    pub detail: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum ChannelHealth {
    Ok,
    Degraded,
    Unavailable,
}

impl ChannelHealth {
    pub fn as_str(self) -> &'static str {
        match self {
            ChannelHealth::Ok => "ok",
            ChannelHealth::Degraded => "degraded",
            ChannelHealth::Unavailable => "unavailable",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum ChannelReason {
    BlockedByUser,
    ForeignWebhook,
    PollingConflict,
    TelegramUnreachable,
}

impl ChannelReason {
    pub fn as_str(self) -> &'static str {
        match self {
            ChannelReason::BlockedByUser => "blocked_by_user",
            ChannelReason::ForeignWebhook => "foreign_webhook",
            ChannelReason::PollingConflict => "polling_conflict",
            ChannelReason::TelegramUnreachable => "telegram_unreachable",
        }
    }
}
