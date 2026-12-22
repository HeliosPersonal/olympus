pub use super::failure::FailureClass;
use crate::{ids::ArtifactId, storage::claims::ClaimRef};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepResult {
    Succeeded,
    Failed {
        class: FailureClass,
        message: String,
    },
    Rejected {
        reason: String,
    },
    GatePassed,
    GateFailed {
        reason: String,
    },
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactRef {
    pub artifact_id: ArtifactId,
    pub name: String,
}
#[derive(Debug, Clone)]
pub struct StepReceipt {
    pub claim: ClaimRef,
    pub result: StepResult,
    pub artifacts: Vec<ArtifactRef>,
    pub detail: serde_json::Value,
}
#[derive(Debug)]
pub enum CommitOutcome {
    Committed {
        receipt_id: Uuid,
        unblocked: Vec<crate::ids::StepId>,
        run_status: crate::domain::status::RunStatus,
    },
    Duplicate {
        receipt_id: Uuid,
    },
    Stale,
}
