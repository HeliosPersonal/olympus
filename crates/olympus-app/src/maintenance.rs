//! Port of the operational snapshot, the retention list and the audit checkpoint (AC-14).

use async_trait::async_trait;
use olympus_domain::{artifacts::key::StorageKey, maintenance::OpsSnapshot};

#[derive(Debug, thiserror::Error)]
pub enum MaintenanceError {
    #[error("maintenance storage: {0}")]
    Storage(String),
}

#[async_trait]
pub trait Maintenance: Send + Sync {
    /// The database values of the snapshot, with the tick age of `worker_id`.
    async fn snapshot(&self, worker_id: &str) -> Result<OpsSnapshot, MaintenanceError>;
    /// Storage keys whose files the retention table removes.
    async fn expired_objects(&self) -> Result<Vec<StorageKey>, MaintenanceError>;
    /// Writes today's audit checkpoint; a second call on the same UTC date changes nothing.
    async fn write_audit_checkpoint(&self) -> Result<(), MaintenanceError>;
}
