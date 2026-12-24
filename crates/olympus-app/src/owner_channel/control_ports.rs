//! Ports of the owner's controls: action tokens, run control, the reads and preferences.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_domain::{
    domain::{actor::Actor, status::RunStatus, status::StepStatus},
    ids::{MemberId, ProjectId, RunId, TaskId},
    owner_channel::{
        BotActionKind, InboxLine, ParkedLine, PauseOutcome, Preferences, ResumeOutcome,
        RetryOutcome, RunChange, RunLine, SteeringEvent, Target,
    },
};
use uuid::Uuid;

use crate::{capacity::CapacityError, execution::AdapterError, tasks::TaskError};

/// A button to issue.
#[derive(Debug, Clone)]
pub struct NewAction {
    pub member_id: MemberId,
    pub chat_id: i64,
    pub decision_key: String,
    pub action: BotActionKind,
    pub target: Target,
    pub ttl_secs: i64,
}

#[derive(Debug, Clone)]
pub struct RedeemedAction {
    pub id: Uuid,
    pub action: BotActionKind,
    pub target: Target,
    pub decision_key: String,
}

#[derive(Debug, thiserror::Error)]
pub enum TokenError {
    #[error("unknown token")]
    Unknown,
    #[error("token expired")]
    Expired,
    #[error("token already used")]
    Used {
        at: DateTime<Utc>,
        result: Option<String>,
    },
    #[error("the target changed since the button was made")]
    Stale { current: String },
    /// The message is the adapter error's own.
    #[error(transparent)]
    Other(AdapterError),
}

#[derive(Debug, thiserror::Error)]
pub enum ControlError {
    #[error("run not found")]
    RunNotFound,
    #[error(transparent)]
    Capacity(CapacityError),
    #[error(transparent)]
    Task(TaskError),
    #[error(transparent)]
    Other(AdapterError),
}

#[derive(Debug, thiserror::Error)]
pub enum PrefError {
    #[error("unknown locale")]
    InvalidLocale,
    #[error("unknown time zone")]
    InvalidTimezone,
    #[error("invalid time in {0}")]
    InvalidTime(&'static str),
    #[error(transparent)]
    Other(AdapterError),
}

/// The pause the owner set from Telegram.
#[derive(Debug, Clone, Copy)]
pub struct ActivePause {
    pub previous_max_active: i32,
    pub paused_at: DateTime<Utc>,
}

/// One command or button press to audit. No free text.
#[derive(Debug, Clone)]
pub struct AuditEntry {
    pub member: MemberId,
    pub update_id: i64,
    pub command: Option<String>,
    pub action: Option<BotActionKind>,
    pub target: Option<String>,
    pub run_id: Option<RunId>,
    pub outcome: &'static str,
}

/// Single-use tokens of the message buttons.
#[async_trait]
pub trait ActionTokens: Send + Sync {
    async fn issue(&self, action: NewAction) -> Result<String, TokenError>;
    /// What the member's token names, whether or not it can still be used.
    async fn peek(
        &self,
        token: &str,
        member: MemberId,
    ) -> Result<Option<RedeemedAction>, TokenError>;
    async fn redeem(
        &self,
        token: &str,
        update_id: i64,
        member: MemberId,
    ) -> Result<RedeemedAction, TokenError>;
    async fn finish(&self, id: Uuid, result: &'static str) -> Result<(), TokenError>;
}

/// The owner's pause and resume of one run.
#[async_trait]
pub trait RunControl: Send + Sync {
    async fn pause_run(
        &self,
        actor: &Actor,
        run: RunId,
        channel: &str,
    ) -> Result<PauseOutcome, ControlError>;
    async fn resume_run(
        &self,
        actor: &Actor,
        project: Option<ProjectId>,
        run: RunId,
        channel: &str,
    ) -> Result<ResumeOutcome, ControlError>;
    /// Runs the failed step of the run again.
    async fn retry_run(
        &self,
        actor: &Actor,
        run: RunId,
        channel: &str,
    ) -> Result<RetryOutcome, ControlError>;
}

type R<T> = Result<T, ControlError>;

/// The reads and records behind the owner's commands.
#[async_trait]
pub trait OwnerStore: Send + Sync {
    /// The total and the oldest lines.
    async fn inbox_lines(&self, limit: i64) -> R<(i64, Vec<InboxLine>)>;
    async fn find_task(&self, key: &str) -> R<Option<(ProjectId, TaskId)>>;
    async fn task_run(
        &self,
        task: TaskId,
    ) -> R<(
        Option<(RunStatus, Option<String>)>,
        Option<(String, StepStatus)>,
    )>;
    async fn live_runs(&self, limit: i64) -> R<Vec<RunLine>>;
    async fn run_line(&self, run: RunId) -> R<Option<RunLine>>;
    async fn parked(&self, limit: i64) -> R<Vec<ParkedLine>>;
    async fn recent_runs(&self, limit: i64) -> R<Vec<(ProjectId, RunId, String)>>;
    async fn active_pause(&self) -> R<Option<ActivePause>>;
    async fn save_pause(&self, actor: &Actor, previous: i32) -> R<()>;
    async fn end_pause(&self) -> R<()>;
    async fn audit(&self, entry: AuditEntry) -> R<()>;
    /// The newest pause, resume, rerun or cancel request of the run.
    async fn last_change(&self, run: RunId) -> R<Option<RunChange>>;
    /// The newest `limit` applied steering actions from Telegram, oldest first.
    async fn steering(&self, run: RunId, limit: i64) -> R<Vec<SteeringEvent>>;
}

#[async_trait]
pub trait OwnerPreferences: Send + Sync {
    /// The defaults when nothing was saved.
    async fn get(&self, member: MemberId) -> Result<Preferences, PrefError>;
    async fn save(&self, member: MemberId, p: &Preferences) -> Result<(), PrefError>;
}

/// The cost of one run; `None` when it is not fully recorded.
#[async_trait]
pub trait RunUsage: Send + Sync {
    async fn run_usd_micros(&self, project: ProjectId, run: RunId) -> Option<u64>;
}
