//! Test cost sources installed with `AppState::with_cost` (rust-core T15).

use async_trait::async_trait;
use olympus_app::cost::{CostError, CostSource, PullRequestCost, RunCost, TaskCost};
use olympus_domain::ids::{ProjectId, RunId, TaskId};
use std::collections::HashMap;

pub const RUN_USD_MICROS: u64 = 1_234_567;
pub const TASK_USD_MICROS: u64 = 2_469_134;

/// The fixture figures: the run costs `RUN_USD_MICROS`, pull requests #7 and #8,
/// and every requested task costs `TASK_USD_MICROS`.
pub struct FixedCost;

/// A different run cost over the same run history, for the ETag check.
pub struct OtherCost;

/// Every call fails.
pub struct FailingCost;

pub fn pull_requests() -> Vec<PullRequestCost> {
    vec![
        PullRequestCost {
            number: 7,
            url: "https://github.com/olympus-fixture/repo/pull/7".into(),
            usd_micros: Some(1_000_000),
            usage: None,
        },
        PullRequestCost {
            number: 8,
            url: "https://github.com/olympus-fixture/repo/pull/8".into(),
            usd_micros: Some(234_567),
            usage: None,
        },
    ]
}

#[async_trait]
impl CostSource for FixedCost {
    async fn run_cost(&self, _: ProjectId, _: RunId) -> Result<Option<RunCost>, CostError> {
        Ok(Some(RunCost {
            run_usd_micros: Some(RUN_USD_MICROS),
            pull_requests: pull_requests(),
            usage: None,
        }))
    }

    async fn task_costs(
        &self,
        _: ProjectId,
        tasks: &[TaskId],
    ) -> Result<HashMap<TaskId, TaskCost>, CostError> {
        let cost = || TaskCost {
            usd_micros: Some(TASK_USD_MICROS),
            usage: None,
        };
        Ok(tasks.iter().map(|task| (*task, cost())).collect())
    }
}

#[async_trait]
impl CostSource for OtherCost {
    async fn run_cost(&self, _: ProjectId, _: RunId) -> Result<Option<RunCost>, CostError> {
        Ok(Some(RunCost {
            run_usd_micros: Some(1),
            pull_requests: vec![],
            usage: None,
        }))
    }

    async fn task_costs(
        &self,
        _: ProjectId,
        _: &[TaskId],
    ) -> Result<HashMap<TaskId, TaskCost>, CostError> {
        Ok(HashMap::new())
    }
}

#[async_trait]
impl CostSource for FailingCost {
    async fn run_cost(&self, _: ProjectId, _: RunId) -> Result<Option<RunCost>, CostError> {
        Err(CostError("cost ledger unavailable".into()))
    }

    async fn task_costs(
        &self,
        _: ProjectId,
        _: &[TaskId],
    ) -> Result<HashMap<TaskId, TaskCost>, CostError> {
        Err(CostError("cost ledger unavailable".into()))
    }
}
