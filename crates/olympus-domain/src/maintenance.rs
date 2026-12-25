//! Operational snapshot and retention ages of AC-14.

/// A transcript file is removed when it is older than this.
pub const TRANSCRIPT_TTL_DAYS: i64 = 30;
/// A temporary artifact file is removed when it is older than this.
pub const TEMPORARY_TTL_DAYS: i64 = 7;

/// The operational values of one collection. `None` means the value has no series.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OpsSnapshot {
    pub ready_step_age_seconds: u64,
    pub lease_expirations: u64,
    pub outbox_pending_age_seconds: u64,
    pub job_outcomes: Vec<(String, u64)>,
    pub quota_parked_steps: u64,
    pub db_connections_used: u64,
    pub db_connections_limit: u64,
    /// `None` when the worker has no instance row.
    pub tick_age_seconds: Option<u64>,
    /// Filled by the orchestrator, `None` from the database adapter.
    pub artifact_used_bytes: Option<u64>,
    pub artifact_capacity_bytes: Option<u64>,
    /// `None` when no backup root is configured.
    pub backup_present: Option<bool>,
    pub backup_age_seconds: Option<u64>,
}
