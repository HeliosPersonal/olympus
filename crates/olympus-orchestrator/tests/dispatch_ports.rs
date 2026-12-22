// reason: test code may read the wall clock for lease timestamps
#![allow(clippy::disallowed_methods)]
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use chrono::{Duration, Utc};
use olympus_app::execution::{
    Claim, ExecutionError, HeartbeatOutcome, Housekeeping, StepEngine, WorkQueue,
};
use olympus_domain::{
    domain::actor::Actor, domain::status::NodeKind, domain::status::RunStatus, ids::AttemptId,
    ids::ProjectId, ids::RunId, ids::StepId,
};
use olympus_orchestrator::{
    dispatch::{DispatchOutcome, Dispatcher, StepExecutor, StepReceiptBody},
    queue::QueueWorker,
};
use olympus_postgres::{
    storage::claims::ClaimConfig, storage::claims::ClaimRef, workflow::receipts::CommitOutcome,
    workflow::receipts::StepReceipt, workflow::receipts::StepResult,
};
use olympus_testkit::new_id;

/// Message carried by the adapter error the fake engine reports as contended.
/// `ExecutionError` and `DispatchError` are transparent, so the text reaches the caller.
const CONTENDED: &str = "commit lock contended";

fn claim(kind: NodeKind) -> Claim {
    Claim {
        step_id: StepId(new_id()),
        run_id: RunId(new_id()),
        project_id: ProjectId(new_id()),
        node_key: "node".into(),
        node_kind: kind,
        iteration: 0,
        attempt_id: AttemptId(new_id()),
        attempt_no: 1,
        fencing_token: 1,
        worker_id: "dispatcher".into(),
        lease_expires_at: Utc::now() + Duration::seconds(30),
    }
}

#[derive(Default)]
struct FakeQueue {
    ready: Mutex<VecDeque<Claim>>,
    heartbeats: AtomicUsize,
}

impl FakeQueue {
    fn with(claims: Vec<Claim>) -> Self {
        Self {
            ready: Mutex::new(claims.into()),
            heartbeats: AtomicUsize::new(0),
        }
    }
}

#[async_trait]
impl WorkQueue for FakeQueue {
    async fn claim_next(
        &self,
        _worker_id: &str,
        _cfg: &ClaimConfig,
    ) -> Result<Option<Claim>, ExecutionError> {
        Ok(self.ready.lock().expect("fake lock").pop_front())
    }

    async fn heartbeat(
        &self,
        _claim: &ClaimRef,
        _cfg: &ClaimConfig,
    ) -> Result<HeartbeatOutcome, ExecutionError> {
        self.heartbeats.fetch_add(1, Ordering::SeqCst);
        Ok(HeartbeatOutcome {
            cancel_requested: false,
            lease_expires_at: Utc::now() + Duration::seconds(30),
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

/// Reports `LockContended` for the first `contended_commits` commits, then succeeds.
struct FakeEngine {
    contended_commits: usize,
    commit_calls: AtomicUsize,
    begun: Mutex<Vec<StepId>>,
    reserved: AtomicUsize,
}

impl FakeEngine {
    fn contended(contended_commits: usize) -> Self {
        Self {
            contended_commits,
            commit_calls: AtomicUsize::new(0),
            begun: Mutex::new(vec![]),
            reserved: AtomicUsize::new(0),
        }
    }
}

#[async_trait]
impl StepEngine for FakeEngine {
    async fn begin_wait(&self, claim: &Claim) -> Result<(), ExecutionError> {
        self.begun.lock().expect("fake lock").push(claim.step_id);
        Ok(())
    }

    async fn reserve_operation(&self, _claim: &Claim) -> Result<(), ExecutionError> {
        self.reserved.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    async fn commit_result(
        &self,
        _actor: &Actor,
        _receipt: StepReceipt,
    ) -> Result<CommitOutcome, ExecutionError> {
        let attempt = self.commit_calls.fetch_add(1, Ordering::SeqCst);
        if attempt < self.contended_commits {
            return Err(ExecutionError::LockContended(Box::new(
                std::io::Error::other(CONTENDED),
            )));
        }
        Ok(CommitOutcome::Committed {
            receipt_id: new_id(),
            unblocked: vec![],
            run_status: RunStatus::Running,
        })
    }
}

// The scheduler is not driven by this card's tests, so the fake is only a port stub.
#[allow(dead_code)]
#[derive(Default)]
struct FakeHousekeeping;

#[async_trait]
impl Housekeeping for FakeHousekeeping {
    async fn fire_due_timers(&self, _limit: i64) -> Result<usize, ExecutionError> {
        Ok(0)
    }

    async fn enforce_deadlines(&self) -> Result<usize, ExecutionError> {
        Ok(0)
    }
}

#[derive(Default)]
struct CountingExecutor {
    calls: AtomicUsize,
}

#[async_trait]
impl StepExecutor for CountingExecutor {
    async fn execute(&self, _claim: &Claim) -> StepReceiptBody {
        self.calls.fetch_add(1, Ordering::SeqCst);
        StepReceiptBody {
            result: StepResult::Succeeded,
            artifacts: vec![],
            detail: serde_json::json!({}),
        }
    }
}

fn dispatcher(
    queue: Arc<FakeQueue>,
    engine: Arc<FakeEngine>,
    executor: Arc<CountingExecutor>,
) -> Dispatcher {
    Dispatcher {
        queue: QueueWorker {
            queue,
            worker_id: "dispatcher".into(),
            cfg: ClaimConfig::default(),
        },
        engine,
        executor,
    }
}

#[tokio::test(start_paused = true)]
async fn commit_retries_while_lock_is_contended() {
    let queue = Arc::new(FakeQueue::with(vec![claim(NodeKind::Agent)]));
    let engine = Arc::new(FakeEngine::contended(2));
    let executor = Arc::new(CountingExecutor::default());

    let outcome = dispatcher(queue, engine.clone(), executor.clone())
        .run_once()
        .await
        .unwrap();

    assert!(matches!(
        outcome,
        DispatchOutcome::Completed(CommitOutcome::Committed { .. })
    ));
    assert_eq!(engine.commit_calls.load(Ordering::SeqCst), 3);
    assert_eq!(executor.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn commit_gives_up_after_one_hundred_attempts() {
    let queue = Arc::new(FakeQueue::with(vec![claim(NodeKind::Agent)]));
    let engine = Arc::new(FakeEngine::contended(usize::MAX));
    let executor = Arc::new(CountingExecutor::default());

    let error = dispatcher(queue, engine.clone(), executor.clone())
        .run_once()
        .await
        .expect_err("a commit that stays contended must fail");

    assert_eq!(error.to_string(), CONTENDED);
    assert_eq!(engine.commit_calls.load(Ordering::SeqCst), 100);
    assert_eq!(executor.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn waiting_node_only_begins_wait() {
    for kind in [NodeKind::Human, NodeKind::Wait] {
        let waiting = claim(kind);
        let step = waiting.step_id;
        let queue = Arc::new(FakeQueue::with(vec![waiting]));
        let engine = Arc::new(FakeEngine::contended(0));
        let executor = Arc::new(CountingExecutor::default());

        let outcome = dispatcher(queue.clone(), engine.clone(), executor.clone())
            .run_once()
            .await
            .unwrap();

        assert!(matches!(
            outcome,
            DispatchOutcome::Claimed(ref c) if c.step_id == step
        ));
        assert_eq!(*engine.begun.lock().unwrap(), vec![step]);
        assert_eq!(engine.reserved.load(Ordering::SeqCst), 0);
        assert_eq!(engine.commit_calls.load(Ordering::SeqCst), 0);
        assert_eq!(executor.calls.load(Ordering::SeqCst), 0);
        assert_eq!(queue.heartbeats.load(Ordering::SeqCst), 0);
    }
}
