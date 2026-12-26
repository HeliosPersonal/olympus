//! In-memory ports and executors for worker behaviour that needs no database.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use olympus_app::{
    capacity::{CapacityError, HoldReport, Instance, InstanceRegistry},
    execution::{Claim, ExecutionError, HeartbeatOutcome, Housekeeping, StepEngine, WorkQueue},
    owner_channel::{OutboxError, OutboxProjector},
};
use olympus_domain::{
    clock::Clock,
    domain::{
        actor::Actor,
        status::{NodeKind, RunStatus},
    },
    ids::{AttemptId, ProjectId, RunId, StepId},
    storage::claims::{ClaimConfig, ClaimRef},
    workflow::step_result::{CommitOutcome, StepReceipt, StepResult},
};
use olympus_orchestrator::{
    OrchestratorError,
    dispatch::{StepExecutor, StepReceiptBody},
    worker::{WorkerPorts, WorkerSettings},
};
use olympus_platform::{clock::SystemClock, config::OrchestratorSettings};
use olympus_testkit::new_id;

#[derive(Default)]
pub struct Recorder {
    /// Claims still to hand out.
    pub claims_left: usize,
    pub claimed: usize,
    pub heartbeat_fails: bool,
    pub heartbeats: usize,
    pub holds: usize,
    /// `commit succeeded`, `commit other` and `stop`, in call order.
    pub events: Vec<&'static str>,
}

#[derive(Clone, Default)]
pub struct Ports(Arc<Mutex<Recorder>>);

impl Ports {
    pub fn with(recorder: Recorder) -> Self {
        Self(Arc::new(Mutex::new(recorder)))
    }

    pub fn seen(&self) -> std::sync::MutexGuard<'_, Recorder> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs the orchestrator with these ports and asks it to stop after `stop_after`.
    pub async fn run(
        &self,
        executor: Arc<dyn StepExecutor>,
        slots: usize,
        stop_after: Duration,
    ) -> Result<(), OrchestratorError> {
        let slots = slots.to_string();
        let mut settings = WorkerSettings::from_lookup(
            &|key| (key == "OLYMPUS_ORCH_SLOTS").then(|| slots.clone()),
            10,
        )
        .expect("default worker settings");
        settings.idle_sleep_ms = 5;
        let ports = WorkerPorts {
            queue: Arc::new(self.clone()),
            engine: Arc::new(self.clone()),
            housekeeping: Arc::new(self.clone()),
            instances: Arc::new(self.clone()),
            outbox: Arc::new(self.clone()),
        };
        let base = OrchestratorSettings::from_lookup(&|_| None).expect("default settings");
        let shutdown = tokio::time::sleep(stop_after);
        tokio::time::timeout(
            Duration::from_secs(5),
            olympus_orchestrator::run(base, Some((ports, executor, settings)), shutdown),
        )
        .await
        .expect("the worker returns after the shutdown request")
    }
}

#[async_trait]
impl OutboxProjector for Ports {
    async fn project(&self) -> Result<usize, OutboxError> {
        Ok(0)
    }
}

#[async_trait]
impl WorkQueue for Ports {
    async fn claim_next(
        &self,
        worker_id: &str,
        _cfg: &ClaimConfig,
    ) -> Result<Option<Claim>, ExecutionError> {
        let mut seen = self.seen();
        if seen.claims_left == 0 {
            return Ok(None);
        }
        seen.claims_left -= 1;
        seen.claimed += 1;
        Ok(Some(Claim {
            step_id: StepId(new_id()),
            run_id: RunId(new_id()),
            project_id: ProjectId(new_id()),
            node_key: "dev".into(),
            node_kind: NodeKind::Agent,
            iteration: 0,
            attempt_id: AttemptId(new_id()),
            attempt_no: 1,
            fencing_token: 1,
            worker_id: worker_id.into(),
            lease_expires_at: SystemClock.now(),
        }))
    }

    async fn heartbeat(
        &self,
        _claim: &ClaimRef,
        _cfg: &ClaimConfig,
    ) -> Result<HeartbeatOutcome, ExecutionError> {
        Ok(HeartbeatOutcome {
            cancel_requested: false,
            lease_expires_at: SystemClock.now(),
        })
    }

    async fn reclaim_expired(
        &self,
        _worker_id: &str,
        _cfg: &ClaimConfig,
    ) -> Result<Vec<StepId>, ExecutionError> {
        Ok(vec![])
    }
}

#[async_trait]
impl StepEngine for Ports {
    async fn begin_wait(&self, _claim: &Claim) -> Result<(), ExecutionError> {
        Ok(())
    }

    async fn reserve_operation(&self, _claim: &Claim) -> Result<(), ExecutionError> {
        Ok(())
    }

    async fn commit_result(
        &self,
        _actor: &Actor,
        receipt: StepReceipt,
    ) -> Result<CommitOutcome, ExecutionError> {
        let event = match receipt.result {
            StepResult::Succeeded => "commit succeeded",
            _ => "commit other",
        };
        self.seen().events.push(event);
        Ok(CommitOutcome::Committed {
            receipt_id: new_id(),
            unblocked: vec![],
            run_status: RunStatus::Running,
        })
    }
}

#[async_trait]
impl Housekeeping for Ports {
    async fn fire_due_timers(&self, _limit: i64) -> Result<usize, ExecutionError> {
        Ok(0)
    }

    async fn enforce_deadlines(&self) -> Result<usize, ExecutionError> {
        Ok(0)
    }
}

#[async_trait]
impl InstanceRegistry for Ports {
    async fn heartbeat(&self, _instance: &Instance) -> Result<(), CapacityError> {
        let mut seen = self.seen();
        seen.heartbeats += 1;
        if seen.heartbeat_fails {
            return Err(CapacityError::Other(Box::new(std::io::Error::other(
                "heartbeat refused",
            ))));
        }
        Ok(())
    }

    async fn stop(&self, _worker_id: &str) -> Result<(), CapacityError> {
        self.seen().events.push("stop");
        Ok(())
    }

    async fn hold_unsupported_runs(&self, _actor: &Actor) -> Result<HoldReport, CapacityError> {
        self.seen().holds += 1;
        Ok(HoldReport::default())
    }
}

/// Succeeds after a delay.
pub struct SlowExecutor(pub Duration);

#[async_trait]
impl StepExecutor for SlowExecutor {
    async fn execute(&self, _claim: &Claim) -> StepReceiptBody {
        tokio::time::sleep(self.0).await;
        StepReceiptBody {
            result: StepResult::Succeeded,
            artifacts: vec![],
            detail: serde_json::json!({}),
        }
    }
}

pub struct PanickingExecutor;

#[async_trait]
impl StepExecutor for PanickingExecutor {
    async fn execute(&self, _claim: &Claim) -> StepReceiptBody {
        panic!("the executor panics on purpose")
    }
}
