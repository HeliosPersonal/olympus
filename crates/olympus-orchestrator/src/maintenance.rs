//! Maintenance beside the worker loop: the operational snapshot (AC-14).

use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use olympus_app::maintenance::{Maintenance, MaintenanceError};
use olympus_domain::maintenance::OpsSnapshot;
use olympus_platform::clock::{Clock, SharedClock};
use olympus_platform::{telemetry::ops_metrics::OpsMetrics, volumes};
use tokio::time::{Interval, MissedTickBehavior};

use crate::worker::WorkerConfigError;

const ARTIFACT_ROOT_VAR: &str = "OLYMPUS_ARTIFACT_ROOT";
const CAPACITY_VAR: &str = "OLYMPUS_ARTIFACT_VOLUME_CAPACITY_BYTES";
const BACKUP_ROOT_VAR: &str = "OLYMPUS_BACKUP_ROOT";
const DEFAULT_CAPACITY_BYTES: u64 = 20 << 30;
const COLLECT_EVERY: Duration = Duration::from_secs(30);
const COLLECT_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub struct MaintenanceSettings {
    pub worker_id: String,
    pub artifact_root: Option<PathBuf>,
    pub artifact_capacity_bytes: u64,
    pub backup_root: Option<PathBuf>,
}

impl MaintenanceSettings {
    pub fn from_lookup(
        lookup: &dyn Fn(&str) -> Option<String>,
        worker_id: String,
    ) -> Result<Self, WorkerConfigError> {
        let path = |var| {
            lookup(var)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        let artifact_capacity_bytes = match lookup(CAPACITY_VAR) {
            None => DEFAULT_CAPACITY_BYTES,
            Some(value) => value
                .parse()
                .ok()
                .filter(|bytes| *bytes > 0)
                .ok_or(WorkerConfigError::Invalid(CAPACITY_VAR))?,
        };
        Ok(Self {
            worker_id,
            artifact_root: path(ARTIFACT_ROOT_VAR),
            artifact_capacity_bytes,
            backup_root: path(BACKUP_ROOT_VAR),
        })
    }
}

/// The database snapshot plus the volume and backup values of this host.
/// An unreadable volume omits its series and keeps the rest.
pub async fn collect(
    port: &dyn Maintenance,
    clock: &dyn Clock,
    settings: &MaintenanceSettings,
) -> Result<OpsSnapshot, MaintenanceError> {
    let mut snapshot = port.snapshot(&settings.worker_id).await?;
    if let Some(root) = &settings.artifact_root {
        match volumes::used_bytes(root) {
            Ok(used) => {
                snapshot.artifact_used_bytes = Some(used);
                snapshot.artifact_capacity_bytes = Some(settings.artifact_capacity_bytes);
            }
            Err(error) => tracing::error!(%error, "cannot measure the artifact volume"),
        }
    }
    if let Some(root) = &settings.backup_root {
        snapshot.backup_age_seconds = volumes::backup_age_seconds(root, clock);
        snapshot.backup_present = Some(snapshot.backup_age_seconds.is_some());
    }
    Ok(snapshot)
}

/// Fires at once, then every `period`.
fn every(period: Duration) -> Interval {
    let mut interval = tokio::time::interval(period);
    interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
    interval
}

async fn collect_loop(
    port: &dyn Maintenance,
    clock: &dyn Clock,
    settings: &MaintenanceSettings,
    metrics: &OpsMetrics,
) -> Infallible {
    let mut interval = every(COLLECT_EVERY);
    loop {
        interval.tick().await;
        let collected = tokio::time::timeout(COLLECT_TIMEOUT, collect(port, clock, settings)).await;
        metrics.record(match collected {
            Ok(Ok(snapshot)) => Some(snapshot),
            Ok(Err(error)) => {
                tracing::error!(%error, "cannot collect the operational metrics");
                None
            }
            Err(_) => {
                tracing::error!("collecting the operational metrics timed out");
                None
            }
        });
    }
}

/// Runs the maintenance loops until the future is dropped. A failure never ends a loop.
pub async fn run(
    port: Arc<dyn Maintenance>,
    clock: SharedClock,
    settings: MaintenanceSettings,
    metrics: OpsMetrics,
) -> Infallible {
    collect_loop(port.as_ref(), clock.as_ref(), &settings, &metrics).await
}
