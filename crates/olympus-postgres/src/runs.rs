//! PostgreSQL adapter of the run commands.

use async_trait::async_trait;
use olympus_app::{
    reads::ReadError,
    runs::{NewSignal, RunCommands, SignalError, StartRunCommand, StartRunError, StartRunOutput},
};
use olympus_domain::{
    clock::SharedClock,
    ids::{ProjectId, RunId},
    workflow::{graph::WorkflowGraph, signals::SignalOutcome},
};
use sqlx::PgPool;

use crate::workflow::{
    signals::{self, record_signal},
    start_run::{self, start_run},
};

impl From<start_run::StartRunError> for StartRunError {
    fn from(error: start_run::StartRunError) -> Self {
        use start_run::StartRunError as Source;
        match error {
            Source::Validation(fields) => Self::Validation(fields),
            Source::TaskNotFound => Self::TaskNotFound,
            Source::WorkflowNotFound => Self::WorkflowNotFound,
            Source::StaleTaskRevision { current } => Self::StaleTaskRevision { current },
            Source::StaleWorkflowRevision { current } => Self::StaleWorkflowRevision { current },
            Source::KeyConflict => Self::KeyConflict,
            Source::TaskCancelled => Self::TaskCancelled,
            Source::RunActive { run_id } => Self::RunActive { run_id },
            Source::InvalidState(state) => Self::InvalidState(state),
            Source::SourceUnavailable => Self::SourceUnavailable,
            Source::SourceMismatch => Self::SourceMismatch,
            Source::Database(
                sqlx::Error::PoolTimedOut
                | sqlx::Error::PoolClosed
                | sqlx::Error::Io(_)
                | sqlx::Error::Tls(_),
            ) => Self::Unavailable,
            Source::Injected | Source::Database(_) => Self::Other(Box::new(error)),
        }
    }
}

impl From<signals::SignalError> for SignalError {
    fn from(error: signals::SignalError) -> Self {
        match error {
            signals::SignalError::Rejected(reason) => Self::Rejected(reason),
            signals::SignalError::PayloadTooLarge => Self::PayloadTooLarge,
            signals::SignalError::Denied(denial) => Self::Denied(denial),
            signals::SignalError::Database(_) => Self::Other(Box::new(error)),
        }
    }
}

/// Implements [`RunCommands`] on one pool.
pub struct PgRunCommands {
    pool: PgPool,
    clock: SharedClock,
    mirror: Option<std::sync::Arc<dyn olympus_app::worktrees::mirror::RepositoryMirror>>,
}

impl PgRunCommands {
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
impl RunCommands for PgRunCommands {
    async fn start(&self, command: StartRunCommand) -> Result<StartRunOutput, StartRunError> {
        Ok(match &self.mirror {
            Some(mirror) => {
                start_run::start_run_with_mirror(
                    &self.pool,
                    self.clock.as_ref(),
                    command,
                    mirror.as_ref(),
                )
                .await?
            }
            None => start_run(&self.pool, self.clock.as_ref(), command).await?,
        })
    }

    async fn workflow_graph(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<WorkflowGraph>, ReadError> {
        let graph: Option<serde_json::Value> = sqlx::query_scalar("SELECT w.graph FROM run r JOIN workflow_revision w ON w.id=r.workflow_revision_id WHERE r.id=$1 AND r.project_id=$2")
            .bind(run.as_uuid())
            .bind(project.as_uuid())
            .fetch_optional(&self.pool)
            .await
            .map_err(ReadError::new)?;
        graph
            .map(serde_json::from_value)
            .transpose()
            .map_err(ReadError::new)
    }

    async fn record_signal(&self, signal: NewSignal) -> Result<SignalOutcome, SignalError> {
        Ok(record_signal(&self.pool, self.clock.as_ref(), signal).await?)
    }
}
