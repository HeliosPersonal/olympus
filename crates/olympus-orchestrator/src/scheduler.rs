use olympus_app::execution::{ExecutionError, Housekeeping, WorkQueue};
use olympus_domain::storage::claims::ClaimConfig;

#[derive(Debug, thiserror::Error)]
pub enum SchedulerError {
    #[error(transparent)]
    Execution(#[from] ExecutionError),
}
#[derive(Debug, Default)]
pub struct TickReport {
    pub timers_fired: usize,
    pub steps_reclaimed: usize,
    pub runs_cancelled: usize,
}
pub async fn tick(
    queue: &dyn WorkQueue,
    housekeeping: &dyn Housekeeping,
    worker_id: &str,
    cfg: &ClaimConfig,
) -> Result<TickReport, SchedulerError> {
    let timers_fired = housekeeping.fire_due_timers(100).await?;
    let steps_reclaimed = queue.reclaim_expired(worker_id, cfg).await?.len();
    let runs_cancelled = housekeeping.enforce_deadlines().await?;
    Ok(TickReport {
        timers_fired,
        steps_reclaimed,
        runs_cancelled,
    })
}
