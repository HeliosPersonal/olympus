//! The worker process: several dispatch slots, one tick loop and a graceful stop.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use olympus_app::{
    capacity::{Instance, InstanceRegistry},
    execution::{Housekeeping, StepEngine, WorkQueue},
    owner_channel::OutboxProjector,
};
use olympus_domain::{
    storage::claims::{ClaimConfig, ClaimConfigError},
    workflow::semantics::{SemanticsPolicy, SemanticsVersion},
};
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::MissedTickBehavior;

use crate::dispatch::{DispatchOutcome, Dispatcher, StepExecutor};
use crate::queue::{QueueWorker, new_worker_id};
use crate::scheduler;
use crate::wiring::OrchestratorError;

const ENV_VAR: &str = "OLYMPUS_ENV";
const WORKER_ID_VAR: &str = "OLYMPUS_ORCH_WORKER_ID";
const SLOTS_VAR: &str = "OLYMPUS_ORCH_SLOTS";
const CURRENT_VAR: &str = "OLYMPUS_SEMANTICS_CURRENT";
const SUPPORTED_VAR: &str = "OLYMPUS_SEMANTICS_SUPPORTED";
const IDLE_SLEEP_MS: u64 = 25;

#[derive(Debug, Clone)]
pub struct WorkerSettings {
    pub worker_id: String,
    pub claim: ClaimConfig,
    pub policy: SemanticsPolicy,
    pub slots: usize,
    pub idle_sleep_ms: u64,
    pub tick_ms: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum WorkerConfigError {
    #[error("invalid {0}")]
    Invalid(&'static str),
    #[error("{0} is allowed only when OLYMPUS_ENV=development")]
    DevelopmentOnly(&'static str),
}

/// Refuses `var` outside a development environment.
pub(crate) fn require_development(
    lookup: &dyn Fn(&str) -> Option<String>,
    var: &'static str,
) -> Result<(), WorkerConfigError> {
    if lookup(ENV_VAR).as_deref() == Some("development") {
        Ok(())
    } else {
        Err(WorkerConfigError::DevelopmentOnly(var))
    }
}

fn policy_from_lookup(
    lookup: &dyn Fn(&str) -> Option<String>,
) -> Result<SemanticsPolicy, WorkerConfigError> {
    let (current, supported) = match (lookup(CURRENT_VAR), lookup(SUPPORTED_VAR)) {
        (None, None) => return Ok(SemanticsPolicy::release()),
        (Some(current), Some(supported)) => (current, supported),
        (Some(_), None) => return Err(WorkerConfigError::Invalid(SUPPORTED_VAR)),
        (None, Some(_)) => return Err(WorkerConfigError::Invalid(CURRENT_VAR)),
    };
    require_development(lookup, CURRENT_VAR)?;
    let version = |raw: &str, var| {
        raw.trim()
            .parse()
            .map(SemanticsVersion)
            .map_err(|_| WorkerConfigError::Invalid(var))
    };
    let policy = SemanticsPolicy {
        current: version(&current, CURRENT_VAR)?,
        supported: supported
            .split(',')
            .map(|raw| version(raw, SUPPORTED_VAR))
            .collect::<Result<_, _>>()?,
    };
    policy
        .validate()
        .map_err(|_| WorkerConfigError::Invalid(SUPPORTED_VAR))?;
    Ok(policy)
}

impl WorkerSettings {
    pub fn from_lookup(
        lookup: &dyn Fn(&str) -> Option<String>,
        tick_ms: u64,
    ) -> Result<Self, WorkerConfigError> {
        let worker_id = match lookup(WORKER_ID_VAR) {
            None => new_worker_id(),
            Some(id) if !id.is_empty() => id,
            Some(_) => return Err(WorkerConfigError::Invalid(WORKER_ID_VAR)),
        };
        let slots = match lookup(SLOTS_VAR) {
            None => olympus_platform::runtime_settings::default_value(
                olympus_platform::runtime_settings::Binary::Orchestrator,
                SLOTS_VAR,
            )
            .and_then(|value| value.parse().ok())
            .expect("valid catalogued slot default"),
            Some(raw) => raw
                .parse()
                .ok()
                .filter(|slots| (1..=10).contains(slots))
                .ok_or(WorkerConfigError::Invalid(SLOTS_VAR))?,
        };
        let mut claim = ClaimConfig::from_lookup(lookup).map_err(|error| match error {
            ClaimConfigError::InvalidLookup(var) => WorkerConfigError::Invalid(var),
            ClaimConfigError::InvalidConfiguration => {
                let lease = lookup("OLYMPUS_CLAIM_LEASE_MS")
                    .and_then(|value| value.parse::<i64>().ok())
                    .unwrap_or_else(|| ClaimConfig::default().lease_ms);
                WorkerConfigError::Invalid(if (5_000..=600_000).contains(&lease) {
                    "OLYMPUS_CLAIM_HEARTBEAT_MS"
                } else {
                    "OLYMPUS_CLAIM_LEASE_MS"
                })
            }
        })?;
        let policy = policy_from_lookup(lookup)?;
        claim.supported_semantics = policy.supported.iter().map(|version| version.0).collect();
        Ok(Self {
            worker_id,
            claim,
            policy,
            slots,
            idle_sleep_ms: IDLE_SLEEP_MS,
            tick_ms,
        })
    }
}

#[derive(Clone)]
pub struct WorkerPorts {
    pub queue: Arc<dyn WorkQueue>,
    pub engine: Arc<dyn StepEngine>,
    pub housekeeping: Arc<dyn Housekeeping>,
    pub instances: Arc<dyn InstanceRegistry>,
    pub outbox: Arc<dyn OutboxProjector>,
}

/// Claims and dispatches until `stop` is set; a running dispatch is never cancelled.
async fn slot_loop(dispatcher: Dispatcher, idle: Duration, mut stop: watch::Receiver<bool>) {
    while !*stop.borrow() {
        match dispatcher.run_once().await {
            Ok(DispatchOutcome::Claimed(_) | DispatchOutcome::Completed(_)) => continue,
            Ok(DispatchOutcome::Idle) => {}
            Err(error) => tracing::warn!(%error, "dispatch failed"),
        }
        tokio::select! {
            _ = tokio::time::sleep(idle) => {}
            _ = stop.changed() => {}
        }
    }
}

/// Whether the instance row was written.
async fn heartbeat(instances: &dyn InstanceRegistry, instance: &Instance) -> bool {
    let result = instances.heartbeat(instance).await;
    if let Err(error) = &result {
        tracing::warn!(%error, "orchestrator heartbeat failed");
    }
    result.is_ok()
}

async fn tick(ports: &WorkerPorts, instance: &Instance, claim: &ClaimConfig) {
    // Without its own row this instance would not count as live and could hold the runs it
    // supports, so the hold rule waits for a heartbeat.
    let queue = ports.queue.as_ref();
    let housekeeping = ports.housekeeping.as_ref();
    let result = if heartbeat(ports.instances.as_ref(), instance).await {
        let instances = ports.instances.as_ref();
        scheduler::tick(queue, housekeeping, instances, &instance.worker_id, claim).await
    } else {
        scheduler::upkeep(queue, housekeeping, &instance.worker_id, claim).await
    };
    if let Err(error) = result {
        tracing::warn!(%error, "orchestrator tick failed");
    }
    if let Err(error) = ports.outbox.project().await {
        tracing::warn!(%error, "outbox projection failed");
    }
}

/// Runs `slots` dispatch loops and the tick loop until `shutdown` resolves and every slot
/// has finished its step, then marks the instance stopped. A panicked slot stops the others
/// the same way and is returned as an error.
pub async fn run(
    ports: WorkerPorts,
    executor: Arc<dyn StepExecutor>,
    settings: WorkerSettings,
    shutdown: impl Future<Output = ()>,
) -> Result<(), OrchestratorError> {
    let instance = Instance {
        worker_id: settings.worker_id.clone(),
        current_semantics: settings.policy.current.0,
        supported_semantics: settings.claim.supported_semantics.clone(),
    };
    heartbeat(ports.instances.as_ref(), &instance).await;

    let (stop, stopped) = watch::channel(false);
    let mut slots = JoinSet::new();
    for _ in 0..settings.slots {
        let dispatcher = Dispatcher {
            queue: QueueWorker {
                queue: ports.queue.clone(),
                worker_id: settings.worker_id.clone(),
                cfg: settings.claim.clone(),
            },
            engine: ports.engine.clone(),
            executor: executor.clone(),
        };
        let idle = Duration::from_millis(settings.idle_sleep_ms);
        slots.spawn(slot_loop(dispatcher, idle, stopped.clone()));
    }

    tokio::pin!(shutdown);
    let mut outcome = Ok(());
    let mut ticker = tokio::time::interval(Duration::from_millis(settings.tick_ms));
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = &mut shutdown, if !*stop.borrow() => {
                tracing::info!("shutdown requested, waiting for the running steps");
                stop.send_replace(true);
            }
            joined = slots.join_next() => match joined {
                None => break,
                Some(Err(error)) => {
                    tracing::error!(%error, "dispatch slot failed");
                    outcome = Err(OrchestratorError::SlotFailed);
                    stop.send_replace(true);
                }
                Some(Ok(())) => {}
            },
            _ = ticker.tick() => tick(&ports, &instance, &settings.claim).await,
        }
    }
    if let Err(error) = ports.instances.stop(&settings.worker_id).await {
        tracing::warn!(%error, "cannot mark the orchestrator instance stopped");
    }
    outcome
}
