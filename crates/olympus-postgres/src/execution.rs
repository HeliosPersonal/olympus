//! PostgreSQL adapter of the execution ports.

use async_trait::async_trait;
use olympus_app::execution::{
    Claim, ExecutionError, HeartbeatOutcome, Housekeeping, StepEngine, WorkQueue,
};
use olympus_domain::{
    clock::SharedClock,
    domain::{actor::Actor, status::StepStatus},
    ids::StepId,
    storage::claims::{ClaimConfig, ClaimRef},
    workflow::{
        graph::WorkflowGraph,
        step_result::{CommitOutcome, StepReceipt},
    },
};
use sqlx::{PgPool, Row};

use crate::{
    storage::claims::{self, ClaimError},
    workflow::{
        cancel::{self, CancelError},
        operations::{self, OperationError},
        receipts::{self, CommitError},
        signals::{self, SignalError},
        timers::{self, TimerError},
        transitions::StepRow,
    },
};

impl From<ClaimError> for ExecutionError {
    fn from(error: ClaimError) -> Self {
        match error {
            ClaimError::Stale { .. } => Self::Stale(Box::new(error)),
            ClaimError::LeaseExpired => Self::LeaseExpired(Box::new(error)),
            _ => Self::Other(Box::new(error)),
        }
    }
}

impl From<CommitError> for ExecutionError {
    fn from(error: CommitError) -> Self {
        match error {
            CommitError::LockContended => Self::LockContended(Box::new(error)),
            _ => Self::Other(Box::new(error)),
        }
    }
}

macro_rules! other {
    ($($error:ty),+) => {$(
        impl From<$error> for ExecutionError {
            fn from(error: $error) -> Self {
                Self::Other(Box::new(error))
            }
        }
    )+};
}
other!(SignalError, OperationError, TimerError, CancelError);

fn database(error: sqlx::Error) -> ExecutionError {
    ExecutionError::Other(Box::new(error))
}

/// Implements [`WorkQueue`], [`StepEngine`] and [`Housekeeping`] on one pool.
pub struct PgExecution {
    pool: PgPool,
    clock: SharedClock,
}

impl PgExecution {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }
}

#[async_trait]
impl WorkQueue for PgExecution {
    async fn claim_next(
        &self,
        worker_id: &str,
        cfg: &ClaimConfig,
    ) -> Result<Option<Claim>, ExecutionError> {
        Ok(claims::claim_next(&self.pool, self.clock.as_ref(), worker_id, cfg).await?)
    }

    async fn heartbeat(
        &self,
        claim: &ClaimRef,
        cfg: &ClaimConfig,
    ) -> Result<HeartbeatOutcome, ExecutionError> {
        Ok(claims::heartbeat(&self.pool, self.clock.as_ref(), claim, cfg).await?)
    }

    async fn reclaim_expired(
        &self,
        worker_id: &str,
        cfg: &ClaimConfig,
    ) -> Result<Vec<StepId>, ExecutionError> {
        Ok(claims::reclaim_expired(&self.pool, self.clock.as_ref(), worker_id, cfg).await?)
    }
}

#[async_trait]
impl StepEngine for PgExecution {
    async fn begin_wait(&self, claim: &Claim) -> Result<(), ExecutionError> {
        let mut conn = self.pool.acquire().await.map_err(database)?;
        signals::begin_wait(&mut conn, self.clock.as_ref(), claim).await?;
        Ok(())
    }

    async fn reserve_operation(&self, claim: &Claim) -> Result<(), ExecutionError> {
        let row = sqlx::query("SELECT s.attempt_count,s.max_attempts,s.available_at,w.graph FROM olympus.step s JOIN olympus.run r ON r.id=s.run_id JOIN olympus.workflow_revision w ON w.id=r.workflow_revision_id WHERE s.id=$1").bind(claim.step_id.as_uuid()).fetch_one(&self.pool).await.map_err(database)?;
        let graph: WorkflowGraph = serde_json::from_value(row.try_get("graph").map_err(database)?)
            .map_err(|e| database(sqlx::Error::Decode(Box::new(e))))?;
        let config = graph
            .nodes
            .iter()
            .find(|node| node.key == claim.node_key)
            .map(|node| node.config.clone())
            .ok_or_else(|| {
                database(sqlx::Error::Protocol(
                    "operation node missing from graph".into(),
                ))
            })?;
        let kind = config
            .get("operation")
            .and_then(|v| v.as_str())
            .ok_or_else(|| database(sqlx::Error::Protocol("operation kind missing".into())))?;
        let step = StepRow {
            id: claim.step_id,
            project_id: claim.project_id,
            run_id: claim.run_id,
            node_key: claim.node_key.clone(),
            node_kind: claim.node_kind,
            iteration: claim.iteration,
            status: StepStatus::Claimed,
            fencing_token: claim.fencing_token,
            attempt_count: row.try_get("attempt_count").map_err(database)?,
            max_attempts: row.try_get("max_attempts").map_err(database)?,
            available_at: row.try_get("available_at").map_err(database)?,
        };
        let mut conn = self.pool.acquire().await.map_err(database)?;
        operations::reserve(&mut conn, self.clock.as_ref(), &step, kind, config.clone()).await?;
        Ok(())
    }

    async fn commit_result(
        &self,
        actor: &Actor,
        receipt: StepReceipt,
    ) -> Result<CommitOutcome, ExecutionError> {
        Ok(receipts::commit_result(&self.pool, self.clock.as_ref(), actor, receipt).await?)
    }
}

#[async_trait]
impl Housekeeping for PgExecution {
    async fn fire_due_timers(&self, limit: i64) -> Result<usize, ExecutionError> {
        Ok(timers::fire_due(&self.pool, self.clock.as_ref(), limit)
            .await?
            .len())
    }

    async fn enforce_deadlines(&self) -> Result<usize, ExecutionError> {
        Ok(cancel::enforce_deadlines(&self.pool, self.clock.as_ref())
            .await?
            .len())
    }
}
