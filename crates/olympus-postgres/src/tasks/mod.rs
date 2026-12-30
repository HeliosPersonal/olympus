//! PostgreSQL adapter of the task board.

mod budget;
mod cancel;
mod intake;
mod intake_jobs;
mod intake_result;
mod intake_view;
mod queue;
mod read;
mod recovery;
mod rerun;
mod shared;
mod start;
mod write;

use async_trait::async_trait;
use olympus_app::{
    runs::StartRunOutput,
    tasks::{RerunOutcome, RunCancel, StartTask, TaskBoard, TaskError, TaskFilter, TaskView},
};
use olympus_domain::{
    clock::SharedClock,
    domain::actor::Actor,
    ids::{ProjectId, RunId, TaskId},
    tasks::Brief,
};
use sqlx::PgPool;

pub use intake::PgTaskIntakeStore;
pub(crate) use shared::live_run;
pub(crate) use write::{Draft, audit_draft, insert_draft, lock_task_keys};

/// Implements [`TaskBoard`] on one pool.
pub struct PgTaskBoard {
    pool: PgPool,
    clock: SharedClock,
    mirror: Option<std::sync::Arc<dyn olympus_app::worktrees::mirror::RepositoryMirror>>,
}

impl PgTaskBoard {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self {
            pool,
            clock,
            mirror: None,
        }
    }
    pub fn with_mirror(
        mut self,
        mirror: std::sync::Arc<dyn olympus_app::worktrees::mirror::RepositoryMirror>,
    ) -> Self {
        self.mirror = Some(mirror);
        self
    }
}

#[async_trait]
impl TaskBoard for PgTaskBoard {
    async fn create(
        &self,
        project: ProjectId,
        title: &str,
        actor: &Actor,
    ) -> Result<TaskView, TaskError> {
        self.create_task(project, title, actor).await
    }

    async fn edit(
        &self,
        project: ProjectId,
        task: TaskId,
        expected_revision: i32,
        title: &str,
        brief: Brief,
        actor: &Actor,
    ) -> Result<TaskView, TaskError> {
        self.edit_task(project, task, expected_revision, title, brief, actor)
            .await
    }

    async fn queue(
        &self,
        project: ProjectId,
        task: TaskId,
        priority: i16,
        before: Option<TaskId>,
        actor: &Actor,
    ) -> Result<TaskView, TaskError> {
        self.queue_task(project, task, priority, before, actor)
            .await
    }

    async fn set_budget(
        &self,
        project: ProjectId,
        task: TaskId,
        budget_usd_micros: Option<i64>,
    ) -> Result<TaskView, TaskError> {
        self.set_task_budget(project, task, budget_usd_micros).await
    }

    async fn cancel(
        &self,
        project: ProjectId,
        task: TaskId,
        actor: &Actor,
    ) -> Result<TaskView, TaskError> {
        self.cancel_task(project, task, actor).await
    }

    async fn start(&self, command: StartTask) -> Result<StartRunOutput, TaskError> {
        self.start_task(command).await
    }

    async fn cancel_run(
        &self,
        project: ProjectId,
        run: RunId,
        reason: &str,
        actor: &Actor,
    ) -> Result<RunCancel, TaskError> {
        self.cancel_task_run(project, run, reason, actor).await
    }

    async fn rerun(
        &self,
        project: ProjectId,
        run: RunId,
        node_key: &str,
        actor: &Actor,
    ) -> Result<RerunOutcome, TaskError> {
        self.rerun_step(project, run, node_key, actor, None).await
    }

    async fn get(&self, project: ProjectId, task: TaskId) -> Result<Option<TaskView>, TaskError> {
        self.get_task(project, task).await
    }

    async fn list(
        &self,
        project: ProjectId,
        filter: &TaskFilter,
    ) -> Result<Vec<TaskView>, TaskError> {
        self.list_tasks(project, filter).await
    }

    async fn next_ready(&self, project: ProjectId) -> Result<Option<TaskView>, TaskError> {
        self.next_ready_task(project).await
    }
}
