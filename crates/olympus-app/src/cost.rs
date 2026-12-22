//! Port of recorded usage cost. Agent delivery implements it; until then there is no usage.

use std::collections::HashMap;

use async_trait::async_trait;
use olympus_domain::ids::{ProjectId, RunId, TaskId};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PullRequestCost {
    pub number: u32,
    pub url: String,
    pub usd_micros: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunCost {
    pub run_usd_micros: u64,
    pub pull_requests: Vec<PullRequestCost>,
}

/// Failure of a cost read. The message is the adapter error's own.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct CostError(pub crate::execution::AdapterError);

#[async_trait]
pub trait CostSource: Send + Sync {
    async fn run_cost(&self, project: ProjectId, run: RunId) -> Result<Option<RunCost>, CostError>;

    /// The sum over each task's runs. A task without usage has no entry.
    async fn task_costs(
        &self,
        project: ProjectId,
        tasks: &[TaskId],
    ) -> Result<HashMap<TaskId, u64>, CostError>;
}

/// The source of a deployment that records no usage.
pub struct NoUsage;

#[async_trait]
impl CostSource for NoUsage {
    async fn run_cost(&self, _: ProjectId, _: RunId) -> Result<Option<RunCost>, CostError> {
        Ok(None)
    }

    async fn task_costs(
        &self,
        _: ProjectId,
        _: &[TaskId],
    ) -> Result<HashMap<TaskId, u64>, CostError> {
        Ok(HashMap::new())
    }
}
