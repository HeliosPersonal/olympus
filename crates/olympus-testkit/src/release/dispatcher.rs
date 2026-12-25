//! A deploy workflow in memory.

use std::{
    collections::VecDeque,
    sync::{Mutex, PoisonError},
};

use async_trait::async_trait;
use sqlx::PgPool;
use uuid::Uuid;

use olympus_app::release::dispatch::{
    DispatchError, DispatchRequest, ReleaseDispatcher, WorkflowRunRef,
};

enum Refusal {
    Rejected,
    Unknown,
}

#[derive(Default)]
struct FakeState {
    requests: Vec<DispatchRequest>,
    refusals: VecDeque<Refusal>,
    run_id: Option<String>,
    finds: usize,
    observer: Option<PgPool>,
    states: Vec<String>,
}

/// A deploy workflow in memory: records every dispatch and answers as the test says.
#[derive(Default)]
pub struct FakeDispatcher {
    state: Mutex<FakeState>,
}

impl FakeDispatcher {
    fn state(&self) -> std::sync::MutexGuard<'_, FakeState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// From now on every dispatch reads the stored state of its operation through `admin`.
    pub fn observe_operations(&self, admin: PgPool) {
        self.state().observer = Some(admin);
    }

    /// The operation state seen during each observed dispatch.
    pub fn states_at_dispatch(&self) -> Vec<String> {
        self.state().states.clone()
    }

    /// The next dispatch is refused and nothing starts.
    pub fn reject_next(&self) {
        self.state().refusals.push_back(Refusal::Rejected);
    }

    /// The next dispatch is accepted but its answer is lost.
    pub fn lose_next_answer(&self) {
        self.state().refusals.push_back(Refusal::Unknown);
    }

    /// From now on `find_run` finds this workflow run.
    pub fn set_run(&self, run_id: &str) {
        self.state().run_id = Some(run_id.into());
    }

    /// Every dispatch request, including refused ones.
    pub fn requests(&self) -> Vec<(String, String, String, Uuid)> {
        self.state()
            .requests
            .iter()
            .map(|r| {
                (
                    r.target.clone(),
                    r.image_digest.clone(),
                    r.source_sha.clone(),
                    r.approval_id,
                )
            })
            .collect()
    }

    pub fn find_calls(&self) -> usize {
        self.state().finds
    }
}

#[async_trait]
impl ReleaseDispatcher for FakeDispatcher {
    async fn dispatch(&self, req: &DispatchRequest) -> Result<(), DispatchError> {
        let observer = self.state().observer.clone();
        if let Some(admin) = observer {
            let seen: String = sqlx::query_scalar("SELECT o.state::text FROM olympus.operation o JOIN olympus.release_approval ra ON ra.project_id = o.project_id AND ra.operation_key = o.operation_key WHERE ra.approval_id = $1")
                .bind(req.approval_id)
                .fetch_one(&admin)
                .await
                .expect("the operation of the dispatched approval");
            self.state().states.push(seen);
        }
        let mut state = self.state();
        state.requests.push(DispatchRequest {
            target: req.target.clone(),
            image_digest: req.image_digest.clone(),
            source_sha: req.source_sha.clone(),
            approval_id: req.approval_id,
        });
        match state.refusals.pop_front() {
            Some(Refusal::Rejected) => Err(DispatchError::Rejected("refused by fixture".into())),
            Some(Refusal::Unknown) => Err(DispatchError::Unknown),
            None => Ok(()),
        }
    }

    async fn find_run(&self, _approval_id: Uuid) -> Result<Option<WorkflowRunRef>, DispatchError> {
        let mut state = self.state();
        state.finds += 1;
        Ok(state.run_id.clone().map(|run_id| WorkflowRunRef {
            run_id,
            status: "in_progress".into(),
        }))
    }
}
