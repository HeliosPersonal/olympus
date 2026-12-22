//! Ports of the shared agent slot cap and of the worker instance registry.

use async_trait::async_trait;
use olympus_domain::domain::actor::Actor;

use crate::execution::AdapterError;

/// The shared cap and the slots in use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentCap {
    pub max_active: i32,
    pub active: i64,
}

/// What a worker process announces about itself.
#[derive(Debug, Clone)]
pub struct Instance {
    pub worker_id: String,
    pub current_semantics: i32,
    pub supported_semantics: Vec<i32>,
}

/// Runs held and resumed by one pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HoldReport {
    pub held: usize,
    pub resumed: usize,
}

#[derive(Debug, thiserror::Error)]
pub enum CapacityError {
    #[error("max_active out of range: {0}")]
    OutOfRange(i32),
    #[error(transparent)]
    Other(AdapterError),
}

/// The cap of concurrent agent Jobs.
#[async_trait]
pub trait CapacityControl: Send + Sync {
    async fn agent_cap(&self) -> Result<AgentCap, CapacityError>;

    /// 0..=1000. Returns the previous value and audits the change, one transaction.
    async fn set_max_active(&self, actor: &Actor, value: i32) -> Result<i32, CapacityError>;
}

/// Live worker instances and the runs no live worker can continue.
#[async_trait]
pub trait InstanceRegistry: Send + Sync {
    /// Upserts the row with `last_seen_at = now` and `stopped_at = NULL`.
    async fn heartbeat(&self, instance: &Instance) -> Result<(), CapacityError>;

    /// Sets `stopped_at = now`.
    async fn stop(&self, worker_id: &str) -> Result<(), CapacityError>;

    async fn hold_unsupported_runs(&self, actor: &Actor) -> Result<HoldReport, CapacityError>;
}
