//! Port of recorded usage cost.
//!
//! An amount is the API-equivalent estimate. It is the sum of what is known, so it is a lower
//! bound when its breakdown has incomplete or unpriced attempts.

use std::collections::HashMap;

use async_trait::async_trait;
use olympus_domain::ids::{ProjectId, RunId, TaskId};
pub use olympus_domain::usage::Breakdown;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PullRequestCost {
    pub number: u32,
    pub url: String,
    pub usd_micros: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<Breakdown>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunCost {
    pub run_usd_micros: Option<u64>,
    pub pull_requests: Vec<PullRequestCost>,
    pub usage: Option<Breakdown>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskCost {
    pub usd_micros: Option<u64>,
    pub usage: Option<Breakdown>,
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
    ) -> Result<HashMap<TaskId, TaskCost>, CostError>;
}

/// The source that knows no usage.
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
    ) -> Result<HashMap<TaskId, TaskCost>, CostError> {
        Ok(HashMap::new())
    }
}
