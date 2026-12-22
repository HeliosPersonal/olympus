use olympus_app::{
    capacity::{CapacityError, InstanceRegistry},
    execution::{ExecutionError, Housekeeping, WorkQueue},
};
use olympus_domain::{domain::actor::Actor, storage::claims::ClaimConfig};

#[derive(Debug, thiserror::Error)]
pub enum SchedulerError {
    #[error(transparent)]
    Execution(#[from] ExecutionError),
    #[error(transparent)]
    Capacity(#[from] CapacityError),
}
#[derive(Debug, Default)]
pub struct TickReport {
    pub timers_fired: usize,
    pub steps_reclaimed: usize,
    pub runs_cancelled: usize,
    pub runs_held: usize,
    pub runs_resumed: usize,
}
/// The duties that do not depend on this instance being registered: timers, expired leases and
/// cancel deadlines.
pub async fn upkeep(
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
        ..TickReport::default()
    })
}
/// [`upkeep`] followed by the hold rule.
pub async fn tick(
    queue: &dyn WorkQueue,
    housekeeping: &dyn Housekeeping,
    instances: &dyn InstanceRegistry,
    worker_id: &str,
    cfg: &ClaimConfig,
) -> Result<TickReport, SchedulerError> {
    let report = upkeep(queue, housekeeping, worker_id, cfg).await?;
    let actor = Actor::Orchestrator(worker_id.to_owned());
    let holds = instances.hold_unsupported_runs(&actor).await?;
    Ok(TickReport {
        runs_held: holds.held,
        runs_resumed: holds.resumed,
        ..report
    })
}
