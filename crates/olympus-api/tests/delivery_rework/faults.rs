//! Wrappers of the real ports that stop the code under test at a chosen point, or answer with a
//! fault.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
};

use async_trait::async_trait;
use bytes::Bytes;
use chrono::{DateTime, Utc};
use futures::StreamExt;
use olympus_app::{
    agent::ports::{AttemptRecordError, AttemptRecords, InstructionSource},
    artifacts::{
        ArtifactView,
        store::{ArtifactStore, ByteStream, ObjectStream, PutLimits, StoreError, StoredObject},
    },
    delivery::ports::{
        AgentLedger, CallStatus, CiLedger, CiReceipt, DeliveryLedgerError, NewQaReview, OutOfScope,
        RunFacts, RunSources, StoredFinding, TranscriptFacts,
    },
    execution::Claim,
    profiles::{ProfileError, RoleProfiles},
    usage::{AttemptUsage, TokenGate, UsageError, UsageLedger},
    workflow::attempt_pin::{AttemptInputPin, AttemptInputs, CurrentBriefError, PinError},
    workflow::repo::RepoReader,
    worktrees::ports::{
        BranchLedgerError, NewRoleBranch, RoleBranchRow, RoleBranches, RunWorkspaceFacts,
        WorktreeGitError,
    },
};
use olympus_blobstore::PvcStore;
use olympus_domain::{
    agent_contract::{AdapterOutcome, ClientKind, TaskEnvelope},
    agent_jobs::JobIds,
    artifacts::key::StorageKey,
    domain::actor::Actor,
    ids::{AttemptId, ProjectId, RunId, StepId},
    profiles::{NewProfile, ProfileRevision},
    tools::OperationKind,
    workflow::{attempt_pin::PinRejection, roles::Role},
};
use olympus_integrations::delivery_sources::GitRunSources;
use olympus_postgres::{
    agent::PgAttemptRecords,
    delivery::PgDeliveryLedger,
    profiles::PgRoleProfiles,
    usage::PgUsageLedger,
    workflow::{attempt_pin::PgAttemptInputs, role_branch::PgRoleBranches},
};
use serde_json::Value;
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

    pub async fn pass(&self) {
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
    /// The next write of a result fails as a lost database does.
    pub lose_result: Mutex<bool>,
    /// The next write of the result bundle to scratch fails: after the result was stored,
    /// before the import.
    pub lose_bundle: Mutex<bool>,
    /// The next write of a head fails: during the import, after the fast-forward.
    pub lose_head: Mutex<bool>,
    /// Text that the store swaps for other text of the same length when it is read, although
    /// the stored object stays as it is.
    pub swap: Mutex<Option<(&'static str, &'static str)>>,
    /// Signalled each time the CI step looks at a tool call that it waits for.
    pub call_read: Notify,
    /// How often the content of a push was read to be scanned.
    pub scans: AtomicU32,
    /// The next question whether the run has a pull request is answered with no, as when the
    /// pull request appears right after it.
    pub miss_pull_request: Mutex<bool>,
    /// The CI step finds the push receipt of this repository, whichever one it asks for.
    pub receipt_of: Mutex<Option<String>>,
    /// The next write of usage fails as a lost database does.
    pub lose_usage: Mutex<bool>,
    /// The next look at the token budget fails the same way.
    pub lose_token_check: Mutex<bool>,
}

fn once(fault: &Mutex<bool>) -> bool {
    std::mem::take(&mut *fault.lock().expect("fault"))
}

pub struct Sources {
    pub real: GitRunSources,
    pub faults: Arc<Faults>,
}

#[async_trait]
impl RunSources for Sources {
    fn repo(&self, slug: &str) -> (Arc<dyn RepoReader>, Arc<dyn InstructionSource>) {
        self.real.repo(slug)
    }

    async fn commit_bundle(
        &self,
        slug: &str,
        commit_sha: &str,
    ) -> Result<Vec<u8>, WorktreeGitError> {
        self.real.commit_bundle(slug, commit_sha).await
    }

    async fn pushed_content(
        &self,
        slug: &str,
        base_sha: &str,
        head_sha: &str,
    ) -> Result<Vec<u8>, WorktreeGitError> {
        self.faults.scans.fetch_add(1, Ordering::SeqCst);
        self.real.pushed_content(slug, base_sha, head_sha).await
    }

    fn scratch_path(&self, name: &str) -> PathBuf {
        self.real.scratch_path(name)
    }

    async fn read_scratch(&self, path: &Path) -> Result<Vec<u8>, WorktreeGitError> {
        self.real.read_scratch(path).await
    }

    async fn write_scratch(&self, path: &Path, bytes: &[u8]) -> Result<(), WorktreeGitError> {
        if once(&self.faults.lose_bundle) {
            return Err(WorktreeGitError::Git("the volume is gone".to_owned()));
        }
        self.real.write_scratch(path, bytes).await
    }

    async fn remove_scratch(&self, path: &Path) {
        self.real.remove_scratch(path).await;
    }

    fn transcript(
        &self,
        lines: &[String],
        requested_model: &str,
        now: DateTime<Utc>,
    ) -> TranscriptFacts {
        self.real.transcript(lines, requested_model, now)
    }
}

pub struct Store {
    pub real: Arc<PvcStore>,
    pub faults: Arc<Faults>,
}

#[async_trait]
impl ArtifactStore for Store {
    async fn put(
        &self,
        key: &StorageKey,
        body: ByteStream,
        limits: PutLimits,
    ) -> Result<StoredObject, StoreError> {
        self.real.put(key, body, limits).await
    }

    async fn get(&self, key: &StorageKey) -> Result<ObjectStream, StoreError> {
        let mut object = self.real.get(key).await?;
        let Some((from, to)) = *self.faults.swap.lock().expect("swap") else {
            return Ok(object);
        };
        let mut bytes = Vec::new();
        while let Some(chunk) = object.stream.next().await {
            bytes.extend_from_slice(&chunk?);
        }
        let mut at = 0;
        while at + from.len() <= bytes.len() {
            if bytes[at..].starts_with(from.as_bytes()) {
                bytes[at..at + to.len()].copy_from_slice(to.as_bytes());
            }
            at += 1;
        }
        Ok(ObjectStream {
            size: object.size,
            stream: Box::pin(futures::stream::iter([Ok(Bytes::from(bytes))])),
        })
    }

    async fn head(&self, key: &StorageKey) -> Result<Option<StoredObject>, StoreError> {
        self.real.head(key).await
    }

    async fn delete(&self, key: &StorageKey) -> Result<(), StoreError> {
        self.real.delete(key).await
    }
}

pub struct Ledger {
    pub real: PgDeliveryLedger,
    pub faults: Arc<Faults>,
}

#[async_trait]
impl AgentLedger for Ledger {
    async fn run_facts(&self, claim: &Claim) -> Result<RunFacts, DeliveryLedgerError> {
        self.real.run_facts(claim).await
    }

    async fn claim_live(&self, claim: &Claim) -> Result<bool, DeliveryLedgerError> {
        self.real.claim_live(claim).await
    }

    async fn record_blocker(
        &self,
        claim: &Claim,
        kind: &'static str,
        detail: Value,
    ) -> Result<(), DeliveryLedgerError> {
        self.real.record_blocker(claim, kind, detail).await
    }

    async fn attempt_artifacts(
        &self,
        claim: &Claim,
    ) -> Result<Vec<ArtifactView>, DeliveryLedgerError> {
        self.real.attempt_artifacts(claim).await
    }

    async fn record_result(
        &self,
        claim: &Claim,
        findings: Vec<StoredFinding>,
        review: Option<NewQaReview>,
        out_of_scope: Vec<OutOfScope>,
    ) -> Result<(), DeliveryLedgerError> {
        if std::mem::take(&mut *self.faults.lose_result.lock().expect("result fault")) {
            return Err(DeliveryLedgerError::Adapter("the database is gone".into()));
        }
        self.real
            .record_result(claim, findings, review, out_of_scope)
            .await
    }

    async fn oracle_findings(&self, run: RunId) -> Result<Vec<StoredFinding>, DeliveryLedgerError> {
        self.real.oracle_findings(run).await
    }

    async fn ci_receipt(&self, run: RunId) -> Result<Option<CiReceipt>, DeliveryLedgerError> {
        self.real.ci_receipt(run).await
    }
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
        if once(&self.faults.lose_head) {
            return Err(BranchLedgerError::Adapter("the database is gone".into()));
        }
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

pub struct Ci {
    pub real: PgDeliveryLedger,
    pub faults: Arc<Faults>,
}

#[async_trait]
impl CiLedger for Ci {
    async fn call(&self, id: Uuid) -> Result<CallStatus, DeliveryLedgerError> {
        let status = self.real.call(id).await;
        self.faults.call_read.notify_one();
        status
    }

    async fn succeeded_call(
        &self,
        run: RunId,
        step: Option<StepId>,
        operation: OperationKind,
        repository: &str,
        head_sha: &str,
    ) -> Result<Option<CallStatus>, DeliveryLedgerError> {
        let stale = self.faults.receipt_of.lock().expect("fault").clone();
        let repository = match (&stale, operation) {
            (Some(old), OperationKind::GitPush) => old,
            _ => repository,
        };
        self.real
            .succeeded_call(run, step, operation, repository, head_sha)
            .await
    }

    async fn has_pull_request(&self, run: RunId) -> Result<bool, DeliveryLedgerError> {
        if once(&self.faults.miss_pull_request) {
            return Ok(false);
        }
        self.real.has_pull_request(run).await
    }
}

pub struct Usage {
    pub real: PgUsageLedger,
    pub faults: Arc<Faults>,
}

#[async_trait]
impl UsageLedger for Usage {
    async fn record(&self, ids: &JobIds, usage: &AttemptUsage) -> Result<bool, UsageError> {
        if once(&self.faults.lose_usage) {
            return Err(UsageError("the database is gone".into()));
        }
        self.real.record(ids, usage).await
    }

    async fn check_run_tokens(
        &self,
        actor: &Actor,
        ids: &JobIds,
        max_run_tokens: u64,
    ) -> Result<TokenGate, UsageError> {
        if once(&self.faults.lose_token_check) {
            return Err(UsageError("the database is gone".into()));
        }
        self.real.check_run_tokens(actor, ids, max_run_tokens).await
    }
}
