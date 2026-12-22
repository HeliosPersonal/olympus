//! Port of task intake, the backlog and the owner's control of runs.

mod error;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_domain::{
    domain::{actor::Actor, status::RunStatus},
    ids::{ProjectId, RunId, TaskId},
    tasks::{Brief, TaskState},
};
use serde::Serialize;

pub use error::TaskError;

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
    pub priority: i16,
    pub queue_position: Option<i64>,
    pub latest_run: Option<LatestRun>,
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
    async fn cancel(
        &self,
        project: ProjectId,
        task: TaskId,
        actor: &Actor,
    ) -> Result<TaskView, TaskError>;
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
