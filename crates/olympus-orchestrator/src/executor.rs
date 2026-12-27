//! Step executors of the worker. No agent runtime exists yet.

use std::sync::Arc;
use std::time::Duration;

use olympus_app::execution::Claim;
use olympus_domain::workflow::step_result::{FailureClass, StepResult};

use crate::dispatch::{StepExecutor, StepReceiptBody};
use crate::worker::{WorkerConfigError, require_development};

/// Stops agent steps until provider credentials are isolated from the Job.
#[cfg(not(feature = "delivery-fixture-dispatch"))]
pub struct CredentialGate {
    pub ledger: Arc<dyn olympus_app::delivery::ports::AgentLedger>,
    pub fallback: Arc<dyn StepExecutor>,
}

#[cfg(not(feature = "delivery-fixture-dispatch"))]
#[async_trait::async_trait]
impl StepExecutor for CredentialGate {
    async fn execute(&self, claim: &Claim) -> StepReceiptBody {
        use olympus_domain::domain::status::NodeKind;
        if claim.node_kind != NodeKind::Agent {
            return self.fallback.execute(claim).await;
        }
        let result = match self
            .ledger
            .record_blocker(
                claim,
                "credential_isolation_required",
                serde_json::json!({}),
            )
            .await
        {
            Ok(()) => StepResult::Rejected {
                reason: "credential_isolation_required".into(),
            },
            Err(_) => StepResult::Failed {
                class: FailureClass::Transient,
                message: "credential isolation gate unavailable".into(),
            },
        };
        receipt(result)
    }
}

const EXECUTOR_VAR: &str = "OLYMPUS_ORCH_EXECUTOR";
const DELAY_VAR: &str = "OLYMPUS_FIXTURE_EXECUTOR_MS";

fn receipt(result: StepResult) -> StepReceiptBody {
    StepReceiptBody {
        result,
        artifacts: vec![],
        detail: serde_json::json!({}),
    }
}

/// Waits `delay` and succeeds. Development only.
pub struct FixtureExecutor {
    pub delay: Duration,
}

#[async_trait::async_trait]
impl StepExecutor for FixtureExecutor {
    async fn execute(&self, _claim: &Claim) -> StepReceiptBody {
        tokio::time::sleep(self.delay).await;
        receipt(StepResult::Succeeded)
    }
}

/// Fails every step for good.
pub struct UnconfiguredExecutor;

#[async_trait::async_trait]
impl StepExecutor for UnconfiguredExecutor {
    async fn execute(&self, _claim: &Claim) -> StepReceiptBody {
        receipt(StepResult::Failed {
            class: FailureClass::Permanent,
            message: "no executor configured".into(),
        })
    }
}

pub fn from_lookup(
    lookup: &dyn Fn(&str) -> Option<String>,
) -> Result<Arc<dyn StepExecutor>, WorkerConfigError> {
    let executor = lookup(EXECUTOR_VAR);
    let delay = lookup(DELAY_VAR);
    if executor.is_some() {
        require_development(lookup, EXECUTOR_VAR)?;
    }
    if delay.is_some() {
        require_development(lookup, DELAY_VAR)?;
    }
    let delay_ms = match delay {
        Some(raw) => raw
            .parse()
            .map_err(|_| WorkerConfigError::Invalid(DELAY_VAR))?,
        None => olympus_platform::runtime_settings::default_value(
            olympus_platform::runtime_settings::Binary::Orchestrator,
            DELAY_VAR,
        )
        .and_then(|value| value.parse().ok())
        .expect("valid catalogued fixture delay default"),
    };
    match executor.as_deref() {
        None => Ok(Arc::new(UnconfiguredExecutor)),
        Some("fixture") => Ok(Arc::new(FixtureExecutor {
            delay: Duration::from_millis(delay_ms),
        })),
        Some(_) => Err(WorkerConfigError::Invalid(EXECUTOR_VAR)),
    }
}
