//! The inputs a role attempt works from.

use async_trait::async_trait;
use olympus_domain::{
    ids::{AttemptId, RunId},
    workflow::{analyst_brief::BriefError, attempt_pin::PinRejection, roles::Role},
};
use uuid::Uuid;

use crate::execution::{AdapterError, Claim};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptInputPin {
    pub attempt_id: AttemptId,
    pub run_id: RunId,
    pub role: Role,
    pub brief_id: Uuid,
    pub context_pack_id: Uuid,
    pub source_revision: String,
}

#[derive(Debug, thiserror::Error)]
pub enum PinError {
    #[error(transparent)]
    Rejected(#[from] PinRejection),
    #[error(transparent)]
    Adapter(AdapterError),
}

#[derive(Debug, thiserror::Error)]
pub enum CurrentBriefError {
    #[error(transparent)]
    Brief(#[from] BriefError),
    #[error(transparent)]
    Adapter(AdapterError),
}

#[async_trait]
pub trait AttemptInputs: Send + Sync {
    /// Pins the current brief and its context pack to the claimed attempt. A repeated call
    /// returns the stored pin.
    async fn pin_attempt_inputs(
        &self,
        claim: &Claim,
        role: Role,
        source_revision: &str,
    ) -> Result<AttemptInputPin, PinError>;

    /// Fails unless `brief_id` is the highest revision of the run's brief.
    async fn require_current(&self, run: RunId, brief_id: Uuid) -> Result<(), CurrentBriefError>;
}
