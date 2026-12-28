//! Port of free-text task intake: its conversation, analysis jobs and proposals.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_domain::{
    ids::{MemberId, ProjectId, TaskId},
    tasks::{
        AnalystInput, AnalystOutput, AuthorKind, FailureCode, FieldChange, IntakeStatus,
        ThreadState,
    },
};
use serde::Serialize;
use uuid::Uuid;

use super::{TaskError, TaskView};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskScope {
    pub project: ProjectId,
    pub task: TaskId,
}

/// A task and the signed-in member who acts on its intake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnerScope {
    pub scope: TaskScope,
    pub member: MemberId,
}

/// One attempt of an analysis job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct JobAttempt {
    pub job_id: Uuid,
    pub attempt: u8,
}

#[derive(Debug, Clone)]
pub struct ClaimedAnalysis {
    pub scope: TaskScope,
    pub attempt: JobAttempt,
    pub lease: Uuid,
    pub input: AnalystInput,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProposalAction {
    Apply,
    Dismiss,
}

#[derive(Debug, Clone, Serialize)]
pub struct IntakeReceipt {
    pub task: TaskView,
    pub intake: IntakeView,
}

#[derive(Debug, Clone, Serialize)]
pub struct IntakeView {
    pub source_text: String,
    pub status: IntakeStatus,
    /// The queued, running or failed analysis.
    pub active_job: Option<ActiveJob>,
    pub threads: Vec<ThreadView>,
    pub changes: Vec<ChangeView>,
    pub proposal: Option<ProposalView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ActiveJob {
    pub id: Uuid,
    pub attempt: u8,
    pub failure_code: Option<FailureCode>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ThreadView {
    pub id: Uuid,
    pub state: ThreadState,
    pub messages: Vec<MessageView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MessageView {
    pub id: Uuid,
    pub author_kind: AuthorKind,
    /// The member of an owner message.
    pub author_id: Option<Uuid>,
    pub text: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChangeView {
    pub job_id: Uuid,
    pub reply_id: Option<Uuid>,
    pub revision: i32,
    pub fields: Vec<FieldChange>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProposalView {
    pub id: Uuid,
    /// The current task revision, which Apply must name.
    pub expected_revision: i32,
    pub fields: Vec<FieldChange>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReplyReceipt {
    pub message: MessageView,
    pub job_id: Uuid,
}

#[derive(Debug, Clone, Serialize)]
pub struct MentionView {
    pub id: Uuid,
    pub task_id: TaskId,
    pub thread_id: Uuid,
    pub message_id: Uuid,
    pub created_at: DateTime<Utc>,
}

/// Free-text intake of one project. Each write is one transaction.
///
/// A task, thread, job, proposal or mention outside the caller's scope is `TaskNotFound`.
#[async_trait]
pub trait TaskIntakeStore: Send + Sync {
    /// Creates a draft and queues its analysis. The same key returns the same task.
    async fn submit(
        &self,
        project: ProjectId,
        member: MemberId,
        key: Uuid,
        text: String,
        locale: String,
    ) -> Result<IntakeReceipt, TaskError>;
    async fn read(&self, owner: OwnerScope) -> Result<IntakeView, TaskError>;
    async fn reply(
        &self,
        owner: OwnerScope,
        thread: Uuid,
        key: Uuid,
        text: String,
    ) -> Result<ReplyReceipt, TaskError>;
    async fn retry(
        &self,
        owner: OwnerScope,
        job: Uuid,
        expected_attempt: u8,
    ) -> Result<JobAttempt, TaskError>;
    async fn resolve_proposal(
        &self,
        owner: OwnerScope,
        proposal: Uuid,
        action: ProposalAction,
        expected_revision: i32,
    ) -> Result<IntakeReceipt, TaskError>;
    async fn unread_mentions(
        &self,
        project: ProjectId,
        member: MemberId,
    ) -> Result<Vec<MentionView>, TaskError>;
    async fn read_mention(
        &self,
        project: ProjectId,
        member: MemberId,
        mention: Uuid,
    ) -> Result<(), TaskError>;
    /// Leases the oldest queued analysis.
    async fn claim_next(&self) -> Result<Option<ClaimedAnalysis>, TaskError>;
    /// Fails the running analyses whose lease ran out and returns their number.
    async fn expire_leases(&self) -> Result<u64, TaskError>;
    /// A stale claim changes nothing.
    async fn complete(
        &self,
        scope: TaskScope,
        attempt: JobAttempt,
        lease: Uuid,
        output: AnalystOutput,
    ) -> Result<(), TaskError>;
    /// A stale claim changes nothing.
    async fn fail(
        &self,
        scope: TaskScope,
        attempt: JobAttempt,
        lease: Uuid,
        code: FailureCode,
    ) -> Result<(), TaskError>;
}
