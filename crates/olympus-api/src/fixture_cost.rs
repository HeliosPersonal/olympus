//! Fixed cost figures for the portal fixture, where no usage is recorded.

use std::collections::HashMap;

use async_trait::async_trait;
use olympus_app::cost::{CostError, CostSource, PullRequestCost, RunCost};
use olympus_domain::ids::{ProjectId, RunId, TaskId};

const RUN_USD_MICROS: u64 = 1_234_567;
const TASK_USD_MICROS: u64 = 2_469_134;

pub struct FixtureCost;

fn pull_request(number: u32, usd_micros: u64) -> PullRequestCost {
    PullRequestCost {
        number,
        url: format!("https://github.com/olympus-fixture/repo/pull/{number}"),
        usd_micros,
    }
}

#[async_trait]
impl CostSource for FixtureCost {
    async fn run_cost(&self, _: ProjectId, _: RunId) -> Result<Option<RunCost>, CostError> {
        Ok(Some(RunCost {
            run_usd_micros: RUN_USD_MICROS,
            pull_requests: vec![pull_request(7, 1_000_000), pull_request(8, 234_567)],
        }))
    }

    async fn task_costs(
        &self,
        _: ProjectId,
        tasks: &[TaskId],
    ) -> Result<HashMap<TaskId, u64>, CostError> {
        Ok(tasks.iter().map(|task| (*task, TASK_USD_MICROS)).collect())
    }
}
