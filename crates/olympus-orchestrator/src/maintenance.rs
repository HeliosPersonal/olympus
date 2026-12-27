//! Maintenance beside the worker loop: the operational snapshot, the retention sweep and the
//! daily audit checkpoint (AC-14).

use std::convert::Infallible;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use olympus_app::maintenance::{Maintenance, MaintenanceError};
use olympus_domain::{
    artifacts::key::{OBJECTS_DIR, StorageKey},
    maintenance::OpsSnapshot,
};
use olympus_platform::clock::{Clock, SharedClock};
use olympus_platform::{telemetry::ops_metrics::OpsMetrics, volumes};
use tokio::time::{Interval, MissedTickBehavior};

use crate::worker::WorkerConfigError;

const ARTIFACT_ROOT_VAR: &str = "OLYMPUS_ARTIFACT_ROOT";
const CAPACITY_VAR: &str = "OLYMPUS_ARTIFACT_VOLUME_CAPACITY_BYTES";
const BACKUP_ROOT_VAR: &str = "OLYMPUS_BACKUP_ROOT";
const COLLECT_EVERY: Duration = Duration::from_secs(30);
const COLLECT_TIMEOUT: Duration = Duration::from_secs(10);
const SWEEP_EVERY: Duration = Duration::from_secs(3600);
const CHECKPOINT_EVERY: Duration = Duration::from_secs(600);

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
            None => olympus_platform::runtime_settings::default_value(
                olympus_platform::runtime_settings::Binary::Orchestrator,
                CAPACITY_VAR,
            )
            .and_then(|value| value.parse().ok())
            .expect("valid catalogued capacity default"),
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
        match volumes::used_bytes(root).await {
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

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SweepReport {
    pub files_removed: u64,
    pub bytes_freed: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum SweepError {
    #[error(transparent)]
    Port(#[from] MaintenanceError),
    #[error("cannot remove {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("object {key} resolves outside the artifact store")]
    OutsideRoot { key: String },
}

/// Removes the files of the expired objects; their rows stay.
/// A failed key does not stop the others; the first failure is returned at the end.
pub async fn sweep(
    port: &dyn Maintenance,
    artifact_root: &Path,
) -> Result<SweepReport, SweepError> {
    let keys = port.expired_objects().await?;
    let mut report = SweepReport::default();
    let objects = artifact_root.join(OBJECTS_DIR);
    let objects = match tokio::fs::canonicalize(&objects).await {
        Ok(objects) => objects,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(report),
        Err(source) => {
            return Err(SweepError::Io {
                path: objects,
                source,
            });
        }
    };
    let mut failure = None;
    for key in &keys {
        match remove_object(&objects, key).await {
            Ok(Some(bytes)) => {
                report.files_removed += 1;
                report.bytes_freed += bytes;
            }
            Ok(None) => {}
            Err(error) => {
                tracing::error!(%error, "cannot remove an expired object");
                failure.get_or_insert(error);
            }
        }
    }
    failure.map_or(Ok(report), Err)
}

/// Removes the regular file of `key` under the canonical `objects` directory and returns its size,
/// or `None` when there is none. Never follows a symlink.
async fn remove_object(objects: &Path, key: &StorageKey) -> Result<Option<u64>, SweepError> {
    let path = objects.join(key.as_str());
    remove_file(&path, key).await.or_else(|error| match error {
        SweepError::Io { source, .. } if source.kind() == ErrorKind::NotFound => Ok(None),
        error => Err(error),
    })
}

async fn remove_file(path: &Path, key: &StorageKey) -> Result<Option<u64>, SweepError> {
    let io = |source| SweepError::Io {
        path: path.to_path_buf(),
        source,
    };
    // A symlinked directory on the way makes the canonical parent differ from the expected one.
    if let Some(parent) = path.parent()
        && tokio::fs::canonicalize(parent).await.map_err(io)? != parent
    {
        return Err(SweepError::OutsideRoot {
            key: key.as_str().to_owned(),
        });
    }
    let meta = tokio::fs::symlink_metadata(path).await.map_err(io)?;
    if !meta.is_file() {
        tracing::warn!(key = key.as_str(), "expired object is not a regular file");
        return Ok(None);
    }
    tokio::fs::remove_file(path).await.map_err(io)?;
    Ok(Some(meta.len()))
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

async fn sweep_loop(port: &dyn Maintenance, artifact_root: Option<&Path>) -> Infallible {
    let Some(root) = artifact_root else {
        return std::future::pending().await;
    };
    let mut interval = every(SWEEP_EVERY);
    loop {
        interval.tick().await;
        match sweep(port, root).await {
            Ok(report) => tracing::info!(
                files_removed = report.files_removed,
                bytes_freed = report.bytes_freed,
                "retention sweep finished"
            ),
            Err(error) => tracing::error!(%error, "retention sweep failed"),
        }
    }
}

/// The first call after 00:00 UTC writes the day's checkpoint; later calls change nothing.
async fn checkpoint_loop(port: &dyn Maintenance) -> Infallible {
    let mut interval = every(CHECKPOINT_EVERY);
    loop {
        interval.tick().await;
        if let Err(error) = port.write_audit_checkpoint().await {
            tracing::error!(%error, "cannot write the audit checkpoint");
        }
    }
}

/// Runs the maintenance loops until the future is dropped. A failure never ends a loop.
pub async fn run(
    port: Arc<dyn Maintenance>,
    clock: SharedClock,
    settings: MaintenanceSettings,
    metrics: OpsMetrics,
) -> Infallible {
    tokio::select! {
        never = collect_loop(port.as_ref(), clock.as_ref(), &settings, &metrics) => never,
        never = sweep_loop(port.as_ref(), settings.artifact_root.as_deref()) => never,
        never = checkpoint_loop(port.as_ref()) => never,
    }
}
