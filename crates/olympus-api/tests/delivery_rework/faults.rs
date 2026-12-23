//! Wrappers of the real ports that stop the code under test at a chosen point, or answer with a
//! fault.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use olympus_app::{
    agent::ports::{AttemptRecordError, AttemptRecords},
    execution::Claim,
    profiles::{ProfileError, RoleProfiles},
    workflow::attempt_pin::{AttemptInputPin, AttemptInputs, CurrentBriefError, PinError},
    worktrees::ports::{
        BranchLedgerError, NewRoleBranch, RoleBranchRow, RoleBranches, RunWorkspaceFacts,
    },
};
use olympus_domain::{
    agent_contract::{AdapterOutcome, ClientKind, TaskEnvelope},
    domain::actor::Actor,
    ids::{AttemptId, ProjectId, RunId},
    profiles::{NewProfile, ProfileRevision},
    workflow::{attempt_pin::PinRejection, roles::Role},
};
use olympus_postgres::{
    agent::PgAttemptRecords,
    profiles::PgRoleProfiles,
    workflow::{attempt_pin::PgAttemptInputs, role_branch::PgRoleBranches},
};
use tokio::sync::Notify;
use uuid::Uuid;

/// A point where the code under test waits, when a test has armed it.
#[derive(Default)]
pub struct Gate {
    entered: Notify,
    released: Notify,
}

impl Gate {
    pub async fn entered(&self) {
        self.entered.notified().await;
    }

    pub fn release(&self) {
        self.released.notify_one();
    }
}

#[derive(Default)]
pub struct Stop(Mutex<Option<Arc<Gate>>>);

impl Stop {
    /// The next call that passes this point waits there.
    pub fn arm(&self) -> Arc<Gate> {
        let gate = Arc::new(Gate::default());
        *self.0.lock().expect("stop") = Some(gate.clone());
        gate
    }

    async fn pass(&self) {
        let gate = self.0.lock().expect("stop").take();
        if let Some(gate) = gate {
            gate.entered.notify_one();
            gate.released.notified().await;
        }
    }
}

/// Runs `work` until it waits at the gate. Work that ends before is a failure.
pub async fn stop_at<T>(gate: &Gate, work: &mut (impl Future<Output = T> + Unpin)) {
    tokio::select! {
        _ = work => panic!("ended before the gate"),
        () = gate.entered() => {}
    }
}

/// What the role profile port answers for one role instead of its profile.
#[derive(Debug, Clone, Copy)]
pub enum Profile {
    Missing(Role),
    Of { asked: Role, answered: Role },
}

#[derive(Default)]
pub struct Faults {
    /// Before the envelope of an attempt is pinned, so before its Job is reserved.
    pub pin: Stop,
    /// After the Job and the check of its artifacts, before anything is written from them.
    pub record_client: Stop,
    /// Before a head is stored, so after the fast-forward of an import.
    pub record_head: Stop,
    pub profile: Mutex<Option<Profile>>,
    pub no_brief: Mutex<bool>,
}

pub struct Records {
    pub real: PgAttemptRecords,
    pub faults: Arc<Faults>,
}

#[async_trait]
impl AttemptRecords for Records {
    async fn pin(&self, env: &TaskEnvelope) -> Result<(), AttemptRecordError> {
        self.faults.pin.pass().await;
        self.real.pin(env).await
    }

    async fn record_client(
        &self,
        project: ProjectId,
        attempt: AttemptId,
        client: ClientKind,
        outcome: &AdapterOutcome,
    ) -> Result<(), AttemptRecordError> {
        self.faults.record_client.pass().await;
        self.real
            .record_client(project, attempt, client, outcome)
            .await
    }
}

pub struct Branches {
    pub real: PgRoleBranches,
    pub faults: Arc<Faults>,
}

#[async_trait]
impl RoleBranches for Branches {
    async fn project_slug(&self, project: ProjectId) -> Result<Option<String>, BranchLedgerError> {
        self.real.project_slug(project).await
    }

    async fn branch_run(
        &self,
        project: ProjectId,
        branch: &str,
    ) -> Result<Option<RunId>, BranchLedgerError> {
        self.real.branch_run(project, branch).await
    }

    async fn run_facts(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<RunWorkspaceFacts>, BranchLedgerError> {
        self.real.run_facts(project, run).await
    }

    async fn find(
        &self,
        project: ProjectId,
        run: RunId,
        role: Role,
    ) -> Result<Option<RoleBranchRow>, BranchLedgerError> {
        self.real.find(project, run, role).await
    }

    async fn for_run(&self, run: RunId) -> Result<Vec<(String, RoleBranchRow)>, BranchLedgerError> {
        self.real.for_run(run).await
    }

    async fn insert(
        &self,
        actor: &Actor,
        new: NewRoleBranch,
    ) -> Result<RoleBranchRow, BranchLedgerError> {
        self.real.insert(actor, new).await
    }

    async fn record_conflict(
        &self,
        actor: &Actor,
        project: ProjectId,
        run: RunId,
        role: Role,
        pinned: &str,
        requested: &str,
    ) -> Result<(), BranchLedgerError> {
        self.real
            .record_conflict(actor, project, run, role, pinned, requested)
            .await
    }

    async fn record_head(
        &self,
        actor: &Actor,
        branch: &RoleBranchRow,
        head_sha: &str,
        files_changed: i32,
    ) -> Result<bool, BranchLedgerError> {
        self.faults.record_head.pass().await;
        self.real
            .record_head(actor, branch, head_sha, files_changed)
            .await
    }
}

pub struct Profiles {
    pub real: PgRoleProfiles,
    pub faults: Arc<Faults>,
}

#[async_trait]
impl RoleProfiles for Profiles {
    async fn publish(
        &self,
        actor: &Actor,
        new: NewProfile,
    ) -> Result<ProfileRevision, ProfileError> {
        self.real.publish(actor, new).await
    }

    async fn latest(
        &self,
        project: ProjectId,
        profile_key: &str,
    ) -> Result<Option<ProfileRevision>, ProfileError> {
        let fault = *self.faults.profile.lock().expect("profile fault");
        match fault {
            Some(Profile::Missing(role)) if role.as_str() == profile_key => Ok(None),
            Some(Profile::Of { asked, answered }) if asked.as_str() == profile_key => {
                self.real.latest(project, answered.as_str()).await
            }
            _ => self.real.latest(project, profile_key).await,
        }
    }
}

pub struct Inputs {
    pub real: PgAttemptInputs,
    pub faults: Arc<Faults>,
}

#[async_trait]
impl AttemptInputs for Inputs {
    async fn pin_attempt_inputs(
        &self,
        claim: &Claim,
        role: Role,
        source_revision: &str,
    ) -> Result<AttemptInputPin, PinError> {
        if *self.faults.no_brief.lock().expect("brief fault") {
            return Err(PinError::Rejected(PinRejection::NoBrief));
        }
        self.real
            .pin_attempt_inputs(claim, role, source_revision)
            .await
    }

    async fn require_current(&self, run: RunId, brief_id: Uuid) -> Result<(), CurrentBriefError> {
        self.real.require_current(run, brief_id).await
    }
}
