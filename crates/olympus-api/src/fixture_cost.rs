//! Fixed cost figures for the portal fixture, where no usage is recorded.

use std::collections::HashMap;

use async_trait::async_trait;
use olympus_app::cost::{Breakdown, CostError, CostSource, PullRequestCost, RunCost, TaskCost};
use olympus_domain::ids::{ProjectId, RunId, TaskId};

const RUN_USD_MICROS: u64 = 1_234_567;
const TASK_USD_MICROS: u64 = 2_469_134;

pub struct FixtureCost;

/// A priced breakdown with a share, of which `incomplete` attempts lack complete usage.
fn breakdown(tokens: (u64, u64), estimate: u64, share: u64, incomplete: u32) -> Breakdown {
    Breakdown {
        input_tokens: Some(tokens.0),
        output_tokens: Some(tokens.1),
        api_equivalent_usd_micros: Some(estimate),
        allocated_share_usd_micros: Some(share),
        incomplete_attempts: incomplete,
        unpriced_attempts: 0,
        unshared_attempts: 0,
        pricing_revisions: vec![1],
    }
}

fn pull_request(number: u32, usd_micros: u64, usage: Option<Breakdown>) -> PullRequestCost {
    PullRequestCost {
        number,
        url: format!("https://github.com/olympus-fixture/repo/pull/{number}"),
        usd_micros: Some(usd_micros),
        usage,
    }
}

#[async_trait]
impl CostSource for FixtureCost {
    async fn run_cost(&self, _: ProjectId, _: RunId) -> Result<Option<RunCost>, CostError> {
        Ok(Some(RunCost {
            run_usd_micros: Some(RUN_USD_MICROS),
            pull_requests: vec![
                pull_request(
                    7,
                    1_000_000,
                    Some(breakdown((10_000, 2_000), 1_000_000, 300_000, 0)),
                ),
                pull_request(8, 234_567, None),
            ],
            usage: Some(breakdown((12_345, 3_210), RUN_USD_MICROS, 400_000, 2)),
        }))
    }

    async fn task_costs(
        &self,
        _: ProjectId,
        tasks: &[TaskId],
    ) -> Result<HashMap<TaskId, TaskCost>, CostError> {
        let cost = || TaskCost {
            usd_micros: Some(TASK_USD_MICROS),
            usage: Some(breakdown((24_690, 6_420), TASK_USD_MICROS, 800_000, 0)),
        };
        Ok(tasks.iter().map(|task| (*task, cost())).collect())
    }
}
