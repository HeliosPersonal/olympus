//! Port of task intake, the backlog and the owner's control of runs.

mod analyst;
mod error;
mod intake;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_domain::{
    domain::{actor::Actor, status::RunStatus},
    ids::{ProjectId, RunId, StepId, TaskId},
    tasks::{Brief, TaskState},
    workflow::{
        request_key::RequestKey,
        run_input::{Budget, RolePolicy, Route},
    },
};
use serde::Serialize;

use crate::runs::StartRunOutput;

pub use analyst::TaskAnalyst;
pub use error::TaskError;
pub use intake::{
    ActiveJob, ChangeView, ClaimedAnalysis, IntakeReceipt, IntakeView, JobAttempt, MentionView,
    MessageView, OwnerScope, ProposalAction, ProposalView, ReplyReceipt, TaskIntakeStore,
    TaskScope, ThreadView,
};

#[derive(Debug, Clone, Serialize)]
pub struct TaskView {
    pub id: TaskId,
    pub project_id: ProjectId,
    pub task_key: String,
    pub revision: i32,
    pub title: String,
    /// As stored.
    pub brief: serde_json::Value,
    pub state: TaskState,
    /// Whether the owner may queue the task, or queue it again.
    pub queueable: bool,
    pub priority: i16,
    pub queue_position: Option<i64>,
    pub latest_run: Option<LatestRun>,
    /// The cost limit that the next start receives.
    pub budget_usd_micros: Option<i64>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LatestRun {
    pub id: RunId,
    pub status: RunStatus,
    pub status_reason: Option<String>,
    pub workflow_revision: i32,
}

#[derive(Debug, Clone)]
pub struct TaskFilter {
    pub state: Option<TaskState>,
    /// Case-insensitive substring of the title or the task key, 1..=100 characters.
    pub q: Option<String>,
    pub limit: usize,
    pub order: TaskOrder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskOrder {
    Key,
    Backlog,
}

/// An explicit start of a queued task on the latest default workflow.
#[derive(Debug, Clone)]
pub struct StartTask {
    pub project: ProjectId,
    pub task: TaskId,
    pub request_key: RequestKey,
    pub expected_task_revision: i32,
    pub source_revision: String,
    pub budget: Budget,
    pub route: Route,
    pub role_policy: RolePolicy,
    pub actor: Actor,
}

#[derive(Debug, Clone, Serialize)]
pub struct RerunOutcome {
    pub run_id: RunId,
    pub step_id: StepId,
    pub iteration: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunCancel {
    Requested { cancelling: bool },
    AlreadyRequested,
}

/// The task operations of one project. Each write is one transaction.
#[async_trait]
pub trait TaskBoard: Send + Sync {
    async fn create(
        &self,
        project: ProjectId,
        title: &str,
        actor: &Actor,
    ) -> Result<TaskView, TaskError>;
    async fn edit(
        &self,
        project: ProjectId,
        task: TaskId,
        expected_revision: i32,
        title: &str,
        brief: Brief,
        actor: &Actor,
    ) -> Result<TaskView, TaskError>;
    /// `before` is another task of the project that has a queue position.
    async fn queue(
        &self,
        project: ProjectId,
        task: TaskId,
        priority: i16,
        before: Option<TaskId>,
        actor: &Actor,
    ) -> Result<TaskView, TaskError>;
    /// Sets or clears the task's cost limit. A run that exists keeps its own.
    async fn set_budget(
        &self,
        project: ProjectId,
        task: TaskId,
        budget_usd_micros: Option<i64>,
    ) -> Result<TaskView, TaskError>;
    async fn cancel(
        &self,
        project: ProjectId,
        task: TaskId,
        actor: &Actor,
    ) -> Result<TaskView, TaskError>;
    /// The same request key returns the stored response and changes nothing.
    async fn start(&self, command: StartTask) -> Result<StartRunOutput, TaskError>;
    async fn cancel_run(
        &self,
        project: ProjectId,
        run: RunId,
        reason: &str,
        actor: &Actor,
    ) -> Result<RunCancel, TaskError>;
    async fn rerun(
        &self,
        project: ProjectId,
        run: RunId,
        node_key: &str,
        actor: &Actor,
    ) -> Result<RerunOutcome, TaskError>;
    /// `None` when the project has no such task.
    async fn get(&self, project: ProjectId, task: TaskId) -> Result<Option<TaskView>, TaskError>;
    async fn list(
        &self,
        project: ProjectId,
        filter: &TaskFilter,
    ) -> Result<Vec<TaskView>, TaskError>;
    /// The first startable task in backlog order.
    async fn next_ready(&self, project: ProjectId) -> Result<Option<TaskView>, TaskError>;
}
