use olympus_core::{
    clock::Clock,
    storage::claims::{self, ClaimConfig, ClaimError},
    workflow::{
        cancel::{self, CancelError},
        timers::{self, TimerError},
    },
};
use sqlx::PgPool;

#[derive(Debug, thiserror::Error)]
pub enum SchedulerError {
    #[error(transparent)]
    Timer(#[from] TimerError),
    #[error(transparent)]
    Claim(#[from] ClaimError),
    #[error(transparent)]
    Cancel(#[from] CancelError),
}
#[derive(Debug, Default)]
pub struct TickReport {
    pub timers_fired: usize,
    pub steps_reclaimed: usize,
    pub runs_cancelled: usize,
}
pub async fn tick(
    pool: &PgPool,
    clock: &dyn Clock,
    worker_id: &str,
    cfg: &ClaimConfig,
) -> Result<TickReport, SchedulerError> {
    let timers_fired = timers::fire_due(pool, clock, 100).await?.len();
    let steps_reclaimed = claims::reclaim_expired(pool, clock, worker_id, cfg)
        .await?
        .len();
    let runs_cancelled = cancel::enforce_deadlines(pool, clock).await?.len();
    Ok(TickReport {
        timers_fired,
        steps_reclaimed,
        runs_cancelled,
    })
}
