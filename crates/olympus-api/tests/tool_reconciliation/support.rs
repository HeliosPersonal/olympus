//! What the tests of this binary add to the world of `scoped_tools`: the cases of the four
//! operations, wrappers of the ports that stop or pause an executor at one point, outside
//! changes of the provider and reads of the operation rows.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use async_trait::async_trait;
use chrono::{DateTime, SecondsFormat, TimeDelta, Utc};
use olympus_app::{
    execution::Claim,
    tools::{
        BranchPush, CallEnd, DispatchGate, Due, GithubApi, GithubError, GrantError,
        InstallationToken, NewPullRequest, OperationLedger, OperationRecord, ProtectError,
        PullRequestInfo, PullRequestPatch, RecoverReport, RemoteBranches, Reservation, Submission,
        Taken, ToolCall, ToolExecutor, ToolLedger, ToolLedgerError, ToolPorts, WorkflowRunInfo,
        WriteResult,
    },
    worktrees::ports::{DirState, TreeScan, WorktreeGitError, WorktreeRepository},
};
use olympus_domain::{
    domain::actor::Actor,
    ids::{ProjectId, RunId},
    redact::Redactor,
    tools::{
        BlockReason, CheckRun, Operation, OperationRole, Permissions, Review, ToolDenied,
        ToolGrant, ToolRequest, ci_input, operation_key, write_target,
    },
    workflow::scope::ChangedPath,
};
use olympus_integrations::{github::GitCliRemote, worktrees::GitWorktrees};
use olympus_postgres::{tools::PgToolLedger, workflow::role_branch::PgRoleBranches};
use olympus_testkit::github::Endpoint;
use serde_json::{Value, json};
use sqlx::Row;
use tokio::sync::Notify;
use uuid::Uuid;

use crate::world::{REPO, World, actor, git};

pub const TITLE: &str = "Add the widget";
pub const UPDATED_TITLE: &str = "Add two widgets";
pub const BODY: &str = "It works.";

/// Developer work that also changes a protected path, so a push stores flagged paths.
pub const DEV_FILES: [(&str, &str); 2] = [
    ("src/a.rs", "// a\n"),
    ("Dockerfile", "FROM scratch\nLABEL changed=1\n"),
];

pub fn report(
    examined: usize,
    confirmed: usize,
    sent: usize,
    blocked: usize,
    open: usize,
    failed: usize,
) -> RecoverReport {
    RecoverReport {
        examined,
        confirmed,
        sent,
        blocked,
        open,
        failed,
        errors: 0,
    }
}

/// A restarted process: a new executor on new ports.
pub fn restart(world: &World) -> ToolExecutor {
    world.executor()
}

pub async fn recover(world: &World) -> RecoverReport {
    restart(world).recover(10).await.expect("recover")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Push,
    PrOpen,
    PrUpdate,
    Ci,
}

pub const KINDS: [Kind; 4] = [Kind::Push, Kind::PrOpen, Kind::PrUpdate, Kind::Ci];

impl Kind {
    pub fn role(self) -> OperationRole {
        match self {
            Self::Ci => OperationRole::Integration,
            Self::Push | Self::PrOpen | Self::PrUpdate => OperationRole::Developer,
        }
    }

    pub fn write(self) -> Endpoint {
        match self {
            Self::Push => Endpoint::Push,
            Self::PrOpen => Endpoint::PrCreate,
            Self::PrUpdate => Endpoint::PrUpdate,
            Self::Ci => Endpoint::Dispatch,
        }
    }

    pub fn read(self) -> Endpoint {
        match self {
            Self::Push => Endpoint::BranchHead,
            Self::PrOpen => Endpoint::PrFind,
            Self::PrUpdate => Endpoint::PrRead,
            Self::Ci => Endpoint::Runs,
        }
    }

    /// The `operation.kind` column.
    pub fn row_kind(self) -> &'static str {
        match self {
            Self::Push => "tool_git_push",
            Self::PrOpen => "tool_pr_open",
            Self::PrUpdate => "tool_pr_update",
            Self::Ci => "tool_ci_start",
        }
    }
}

/// A request whose prerequisites are done.
pub struct Case {
    pub kind: Kind,
    pub grant: ToolGrant,
    pub operation: Operation,
    /// The head that the operation is about.
    pub head: String,
}

impl Case {
    pub fn role(&self) -> OperationRole {
        self.kind.role()
    }

    pub fn request(&self, world: &World, request_id: &str) -> ToolRequest {
        world.request(&self.grant, request_id, self.operation.clone())
    }

    pub async fn accept(&self, world: &World, request_id: &str) -> Uuid {
        world
            .accept(self.role(), self.request(world, request_id))
            .await
    }

    /// Accepts and executes one call.
    pub async fn run(&self, world: &World, request_id: &str) -> (Uuid, CallEnd) {
        let id = self.accept(world, request_id).await;
        let end = world.execute().await;
        assert_eq!(crate::world::end_id(&end), id);
        (id, end)
    }

    /// Runs a call whose write is applied and whose answer is lost.
    pub async fn run_lost(&self, world: &World, request_id: &str) -> Uuid {
        world.github.lose_response(self.kind.write(), 1);
        let (id, end) = self.run(world, request_id).await;
        assert!(matches!(end, CallEnd::Unknown { .. }), "{end:?}");
        id
    }

    /// Runs a call whose write fails with a 500 and is not applied.
    pub async fn run_unapplied(&self, world: &World, request_id: &str) -> Uuid {
        world.github.fail_next(self.kind.write(), 500);
        let (id, end) = self.run(world, request_id).await;
        assert!(matches!(end, CallEnd::Unknown { .. }), "{end:?}");
        id
    }

    /// The operation key of the request, from the claim of its role.
    pub fn key(&self, world: &World) -> String {
        let claim = world.claim(self.role());
        let request = self.request(world, "key");
        operation_key(
            claim.run_id,
            &claim.node_key,
            claim.iteration,
            &write_target(&request),
        )
    }

    /// What has to be reserved before the write, read from the fake.
    pub fn expected_revision(&self, world: &World) -> String {
        match self.kind {
            Kind::Push => world
                .github
                .branch_tip(REPO, &world.branch(self.role()))
                .unwrap_or_else(|| "absent".to_owned()),
            Kind::PrOpen => "no-pull-request".to_owned(),
            Kind::PrUpdate => {
                let updated: DateTime<Utc> = world.github.pull_requests(REPO)[0]["updated_at"]
                    .as_str()
                    .expect("an update time")
                    .parse()
                    .expect("a time");
                updated.to_rfc3339_opts(SecondsFormat::Micros, true)
            }
            Kind::Ci => self.head.clone(),
        }
    }

    pub fn ci_input(&self, world: &World) -> String {
        let claim = world.claim(self.role());
        ci_input(claim.run_id, &claim.node_key, claim.iteration, &self.head)
    }

    /// `(successful write requests since `since`, objects of the fake that show the effect)`.
    pub fn effects(&self, world: &World, since: usize) -> (usize, usize) {
        let writes = world.github.calls()[since..]
            .iter()
            .filter(|call| call.endpoint == self.kind.write())
            .filter(|call| (200..300).contains(&call.status))
            .count();
        let objects = match self.kind {
            Kind::Push => usize::from(
                world.github.branch_tip(REPO, &world.branch(self.role()))
                    == Some(self.head.clone()),
            ),
            Kind::PrOpen => world.github.pull_requests(REPO).len(),
            Kind::PrUpdate => world
                .github
                .pull_requests(REPO)
                .iter()
                .filter(|pull| pull["title"] == UPDATED_TITLE)
                .count(),
            Kind::Ci => world.github.dispatches().len(),
        };
        (writes, objects)
    }

    /// The stored result that a succeeded call has to hold.
    pub fn assert_result(&self, world: &World, result: &Value) {
        match self.kind {
            Kind::Push => assert_eq!(
                *result,
                json!({"branch": world.branch(self.role()), "sha": self.head,
                       "flagged": ["Dockerfile"]})
            ),
            Kind::PrOpen | Kind::PrUpdate => assert_eq!(
                *result,
                json!({"number": 7,
                       "url": format!("{}/{REPO}/pull/7", world.github.api_url())})
            ),
            Kind::Ci => assert_eq!(
                *result,
                json!({"operation_key": self.ci_input(world), "workflow_run_id": 1001})
            ),
        }
    }
}

pub fn pr_open(title: &str) -> Operation {
    Operation::PrOpen {
        base: "main".to_owned(),
        title: title.to_owned(),
        body: BODY.to_owned(),
    }
}

pub fn push_to(head: &str) -> Operation {
    Operation::GitPush {
        head_sha: head.to_owned(),
    }
}

/// The prerequisites of a kind, with a grant of `ttl`.
pub async fn case_with_ttl(world: &World, kind: Kind, ttl: TimeDelta) -> Case {
    let developer = OperationRole::Developer;
    let head = world.work(developer, &DEV_FILES).await;
    if kind == Kind::Ci {
        let qa = world
            .work(OperationRole::Qa, &[("tests/acceptance/a.rs", "// qa\n")])
            .await;
        let composed = world.compose(&head, &qa);
        let grant = world.grant_for(OperationRole::Integration, ttl).await;
        world.push(&grant, "pre-push", &composed).await;
        return Case {
            kind,
            grant,
            operation: Operation::CiStart {
                workflow: "ci.yml".to_owned(),
                head_sha: composed.clone(),
            },
            head: composed,
        };
    }
    let grant = world.grant_for(developer, ttl).await;
    let operation = match kind {
        Kind::Push => push_to(&head),
        Kind::PrOpen => {
            world.push(&grant, "pre-push", &head).await;
            pr_open(TITLE)
        }
        Kind::PrUpdate => {
            world.push(&grant, "pre-push", &head).await;
            world.open(&grant, "pre-open").await;
            Operation::PrUpdate {
                number: 7,
                title: Some(UPDATED_TITLE.to_owned()),
                body: None,
            }
        }
        Kind::Ci => unreachable!("handled above"),
    };
    Case {
        kind,
        grant,
        operation,
        head,
    }
}

pub async fn case(world: &World, kind: Kind) -> Case {
    case_with_ttl(world, kind, TimeDelta::hours(1)).await
}

/// A push case after an earlier executed push, so the branch holds the earlier head.
pub async fn pushed_case(world: &World) -> (Case, String) {
    let developer = OperationRole::Developer;
    let earlier = world.work(developer, &DEV_FILES).await;
    let grant = world.grant(developer).await;
    world.push(&grant, "pre-push", &earlier).await;
    let head = world.work(developer, &[("src/b.rs", "// b\n")]).await;
    let case = Case {
        kind: Kind::Push,
        grant,
        operation: push_to(&head),
        head,
    };
    (case, earlier)
}

/// Where a wrapper stops or pauses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Point {
    JoinEntry,
    ReserveEntry,
    ReserveReturn,
    DispatchReturn,
    WriteEntry,
    WriteReturn,
    CompleteEntry,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Stop,
    Pause,
}

/// The control of the wrappers of one executor.
#[derive(Default)]
pub struct Hooks {
    armed: Mutex<Option<(Point, Mode)>>,
    pub reached: Notify,
    pub resume: Notify,
    /// Makes `changes` of the worktree repository fail from now on.
    pub fail_changes: AtomicBool,
    calls: Mutex<Vec<ToolCall>>,
    records: Mutex<Vec<OperationRecord>>,
}

impl Hooks {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// The first time that `point` is reached, never returns.
    pub fn stop_at(&self, point: Point) {
        *self.armed.lock().expect("armed") = Some((point, Mode::Stop));
    }

    /// The first time that `point` is reached, waits for `resume`.
    pub fn pause_at(&self, point: Point) {
        *self.armed.lock().expect("armed") = Some((point, Mode::Pause));
    }

    async fn hit(&self, point: Point) {
        let mode = {
            let mut armed = self.armed.lock().expect("armed");
            match *armed {
                Some((at, mode)) if at == point => {
                    *armed = None;
                    Some(mode)
                }
                _ => None,
            }
        };
        match mode {
            None => {}
            Some(Mode::Stop) => {
                self.reached.notify_one();
                std::future::pending::<()>().await;
            }
            Some(Mode::Pause) => {
                self.reached.notify_one();
                self.resume.notified().await;
            }
        }
    }

    fn keep_call(&self, call: &ToolCall) {
        self.calls.lock().expect("calls").push(call.clone());
    }

    fn keep_record(&self, record: &OperationRecord) {
        self.records.lock().expect("records").push(record.clone());
    }

    /// The first call that was taken.
    pub fn call(&self) -> ToolCall {
        self.calls.lock().expect("calls")[0].clone()
    }

    /// The newest operation record that passed through.
    pub fn record(&self) -> OperationRecord {
        self.records
            .lock()
            .expect("records")
            .last()
            .expect("an operation record")
            .clone()
    }
}

struct Ledger {
    inner: PgToolLedger,
    hooks: Arc<Hooks>,
}

#[async_trait]
impl ToolLedger for Ledger {
    async fn issue_grant(
        &self,
        actor: &Actor,
        claim: &Claim,
        role: OperationRole,
        repository: &str,
        ttl: TimeDelta,
    ) -> Result<ToolGrant, GrantError> {
        self.inner
            .issue_grant(actor, claim, role, repository, ttl)
            .await
    }

    async fn revoke_grant(
        &self,
        actor: &Actor,
        project: ProjectId,
        grant: Uuid,
    ) -> Result<bool, ToolLedgerError> {
        self.inner.revoke_grant(actor, project, grant).await
    }

    async fn protect_path(
        &self,
        actor: &Actor,
        project: ProjectId,
        pattern: &str,
    ) -> Result<bool, ProtectError> {
        self.inner.protect_path(actor, project, pattern).await
    }

    async fn protected_patterns(&self, project: ProjectId) -> Result<Vec<String>, ToolLedgerError> {
        self.inner.protected_patterns(project).await
    }

    async fn submit(
        &self,
        actor: &Actor,
        claim: &Claim,
        request: &ToolRequest,
    ) -> Result<Submission, ToolLedgerError> {
        self.inner.submit(actor, claim, request).await
    }

    async fn take_next(&self, actor: &Actor) -> Result<Option<Taken>, ToolLedgerError> {
        let taken = self.inner.take_next(actor).await?;
        if let Some(Taken::Call(call)) = &taken {
            self.hooks.keep_call(call);
        }
        Ok(taken)
    }

    async fn deny(
        &self,
        actor: &Actor,
        call: &ToolCall,
        denied: &ToolDenied,
    ) -> Result<(), ToolLedgerError> {
        self.inner.deny(actor, call, denied).await
    }

    async fn complete(
        &self,
        actor: &Actor,
        call: &ToolCall,
        result: &WriteResult,
        flagged: &[String],
    ) -> Result<(), ToolLedgerError> {
        self.hooks.hit(Point::CompleteEntry).await;
        self.inner.complete(actor, call, result, flagged).await
    }

    async fn fail(
        &self,
        actor: &Actor,
        call: &ToolCall,
        reason: &'static str,
    ) -> Result<(), ToolLedgerError> {
        self.inner.fail(actor, call, reason).await
    }
}

#[async_trait]
impl OperationLedger for Ledger {
    async fn join(&self, actor: &Actor, call: &ToolCall) -> Result<Reservation, ToolLedgerError> {
        self.hooks.hit(Point::JoinEntry).await;
        self.inner.join(actor, call).await
    }

    async fn reserve(
        &self,
        actor: &Actor,
        call: &ToolCall,
        expected_revision: &str,
    ) -> Result<Reservation, ToolLedgerError> {
        self.hooks.hit(Point::ReserveEntry).await;
        let reservation = self.inner.reserve(actor, call, expected_revision).await?;
        if let Reservation::Fresh(record) = &reservation {
            self.hooks.keep_record(record);
        }
        self.hooks.hit(Point::ReserveReturn).await;
        Ok(reservation)
    }

    async fn mark_dispatched(
        &self,
        actor: &Actor,
        call: &ToolCall,
        operation: &OperationRecord,
    ) -> Result<DispatchGate, ToolLedgerError> {
        let gate = self.inner.mark_dispatched(actor, call, operation).await?;
        if let DispatchGate::Go(record) = &gate {
            self.hooks.keep_record(record);
        }
        self.hooks.hit(Point::DispatchReturn).await;
        Ok(gate)
    }

    async fn mark_uncertain(
        &self,
        call: &ToolCall,
        operation: &OperationRecord,
    ) -> Result<(), ToolLedgerError> {
        self.inner.mark_uncertain(call, operation).await
    }

    async fn refused(
        &self,
        actor: &Actor,
        call: &ToolCall,
        operation: &OperationRecord,
        reason: &'static str,
    ) -> Result<bool, ToolLedgerError> {
        self.inner.refused(actor, call, operation, reason).await
    }

    async fn mark_unreadable(
        &self,
        actor: &Actor,
        call: &ToolCall,
        operation: &OperationRecord,
    ) -> Result<(), ToolLedgerError> {
        self.inner.mark_unreadable(actor, call, operation).await
    }

    async fn block(
        &self,
        actor: &Actor,
        call: &ToolCall,
        operation: &OperationRecord,
        reason: BlockReason,
    ) -> Result<bool, ToolLedgerError> {
        self.inner.block(actor, call, operation, reason).await
    }

    async fn take_due(&self, actor: &Actor) -> Result<Option<Due>, ToolLedgerError> {
        let due = self.inner.take_due(actor).await?;
        if let Some(due) = &due {
            self.hooks.keep_call(&due.call);
            if let Some(record) = &due.operation {
                self.hooks.keep_record(record);
            }
        }
        Ok(due)
    }
}

struct Api {
    inner: Arc<dyn GithubApi>,
    hooks: Arc<Hooks>,
}

#[async_trait]
impl GithubApi for Api {
    async fn installation_token(
        &self,
        repository: &str,
        permissions: &Permissions,
    ) -> Result<InstallationToken, GithubError> {
        self.inner.installation_token(repository, permissions).await
    }

    async fn branch_head(
        &self,
        token: &InstallationToken,
        branch: &str,
    ) -> Result<Option<String>, GithubError> {
        self.inner.branch_head(token, branch).await
    }

    async fn create_pull_request(
        &self,
        token: &InstallationToken,
        new: &NewPullRequest<'_>,
    ) -> Result<PullRequestInfo, GithubError> {
        self.hooks.hit(Point::WriteEntry).await;
        let answer = self.inner.create_pull_request(token, new).await;
        self.hooks.hit(Point::WriteReturn).await;
        answer
    }

    async fn update_pull_request(
        &self,
        token: &InstallationToken,
        number: i32,
        patch: &PullRequestPatch<'_>,
    ) -> Result<PullRequestInfo, GithubError> {
        self.hooks.hit(Point::WriteEntry).await;
        let answer = self.inner.update_pull_request(token, number, patch).await;
        self.hooks.hit(Point::WriteReturn).await;
        answer
    }

    async fn pull_request(
        &self,
        token: &InstallationToken,
        number: i32,
    ) -> Result<PullRequestInfo, GithubError> {
        self.inner.pull_request(token, number).await
    }

    async fn find_pull_request(
        &self,
        token: &InstallationToken,
        head: &str,
    ) -> Result<Option<PullRequestInfo>, GithubError> {
        self.inner.find_pull_request(token, head).await
    }

    async fn check_runs(
        &self,
        token: &InstallationToken,
        head_sha: &str,
    ) -> Result<Vec<CheckRun>, GithubError> {
        self.inner.check_runs(token, head_sha).await
    }

    async fn reviews(
        &self,
        token: &InstallationToken,
        number: i32,
    ) -> Result<Vec<Review>, GithubError> {
        self.inner.reviews(token, number).await
    }

    async fn dispatch_workflow(
        &self,
        token: &InstallationToken,
        workflow: &str,
        git_ref: &str,
        inputs: &BTreeMap<String, String>,
    ) -> Result<Option<u64>, GithubError> {
        self.hooks.hit(Point::WriteEntry).await;
        let answer = self
            .inner
            .dispatch_workflow(token, workflow, git_ref, inputs)
            .await;
        self.hooks.hit(Point::WriteReturn).await;
        answer
    }

    async fn workflow_runs(
        &self,
        token: &InstallationToken,
        head_sha: &str,
    ) -> Result<Vec<WorkflowRunInfo>, GithubError> {
        self.inner.workflow_runs(token, head_sha).await
    }
}

struct Remote {
    inner: GitCliRemote,
    hooks: Arc<Hooks>,
}

#[async_trait]
impl RemoteBranches for Remote {
    async fn push(
        &self,
        token: &InstallationToken,
        push: &BranchPush<'_>,
    ) -> Result<(), GithubError> {
        self.hooks.hit(Point::WriteEntry).await;
        let answer = self.inner.push(token, push).await;
        self.hooks.hit(Point::WriteReturn).await;
        answer
    }
}

struct Worktrees {
    inner: GitWorktrees,
    hooks: Arc<Hooks>,
}

#[async_trait]
impl WorktreeRepository for Worktrees {
    async fn has_commit(&self, slug: &str, sha: &str) -> Result<bool, WorktreeGitError> {
        self.inner.has_commit(slug, sha).await
    }

    async fn branch_head(
        &self,
        slug: &str,
        branch: &str,
    ) -> Result<Option<String>, WorktreeGitError> {
        self.inner.branch_head(slug, branch).await
    }

    async fn inspect(&self, slug: &str, dir: &str) -> Result<DirState, WorktreeGitError> {
        self.inner.inspect(slug, dir).await
    }

    async fn add(
        &self,
        slug: &str,
        dir: &str,
        branch: &str,
        base: Option<&str>,
    ) -> Result<PathBuf, WorktreeGitError> {
        self.inner.add(slug, dir, branch, base).await
    }

    async fn path(&self, dir: &str) -> Result<PathBuf, WorktreeGitError> {
        self.inner.path(dir).await
    }

    async fn is_ancestor(
        &self,
        slug: &str,
        ancestor: &str,
        head: &str,
    ) -> Result<bool, WorktreeGitError> {
        self.inner.is_ancestor(slug, ancestor, head).await
    }

    async fn scan_tree(
        &self,
        slug: &str,
        base: &str,
        head: &str,
        max_entries: usize,
    ) -> Result<TreeScan, WorktreeGitError> {
        self.inner.scan_tree(slug, base, head, max_entries).await
    }

    async fn changes(
        &self,
        slug: &str,
        base: &str,
        head: &str,
    ) -> Result<Vec<ChangedPath>, WorktreeGitError> {
        if self.hooks.fail_changes.load(Ordering::SeqCst) {
            return Err(WorktreeGitError::Git("too many changes".to_owned()));
        }
        self.inner.changes(slug, base, head).await
    }

    async fn create_bundle(
        &self,
        slug: &str,
        dir: &str,
        branch: &str,
        out: &Path,
    ) -> Result<u64, WorktreeGitError> {
        self.inner.create_bundle(slug, dir, branch, out).await
    }

    async fn read_bundle(
        &self,
        slug: &str,
        dir: &str,
        bundle: &Path,
    ) -> Result<String, WorktreeGitError> {
        self.inner.read_bundle(slug, dir, bundle).await
    }

    async fn settle_bundle(
        &self,
        slug: &str,
        dir: &str,
        accepted: bool,
    ) -> Result<(), WorktreeGitError> {
        self.inner.settle_bundle(slug, dir, accepted).await
    }

    async fn fast_forward(&self, slug: &str, dir: &str, sha: &str) -> Result<(), WorktreeGitError> {
        self.inner.fast_forward(slug, dir, sha).await
    }

    async fn run_ids(&self) -> Result<Vec<RunId>, WorktreeGitError> {
        self.inner.run_ids().await
    }

    async fn remove(&self, slug: Option<&str>, dir: &str) -> Result<bool, WorktreeGitError> {
        self.inner.remove(slug, dir).await
    }

    fn mirror_dir(&self, slug: &str) -> PathBuf {
        self.inner.mirror_dir(slug)
    }
}

/// An executor whose ports run through the wrappers of `hooks`.
pub fn hooked(world: &World, hooks: &Arc<Hooks>) -> ToolExecutor {
    let ports = ToolPorts {
        ledger: Arc::new(Ledger {
            inner: world.ledger(),
            hooks: hooks.clone(),
        }),
        github: Arc::new(Api {
            inner: world.client(),
            hooks: hooks.clone(),
        }),
        remote: Arc::new(Remote {
            inner: GitCliRemote::new(world.endpoints()),
            hooks: hooks.clone(),
        }),
        roles: Arc::new(PgRoleBranches::new(
            world.db.app.clone(),
            world.clock.clone(),
        )),
        git: Arc::new(Worktrees {
            inner: GitWorktrees::new(&world.settings),
            hooks: hooks.clone(),
        }),
    };
    let redactor = Redactor {
        registry: world.registry.clone(),
    };
    ToolExecutor::new(ports, redactor, actor())
}

/// Runs `execute_next` until `point` and drops it there, as a process that stops does.
pub async fn crash(world: &World, point: Point) -> Arc<Hooks> {
    let hooks = Hooks::new();
    hooks.stop_at(point);
    let executor = hooked(world, &hooks);
    tokio::select! {
        end = executor.execute_next() => panic!("did not reach {point:?}: {end:?}"),
        () = hooks.reached.notified() => {}
        () = tokio::time::sleep(Duration::from_secs(60)) => panic!("stuck before {point:?}"),
    }
    hooks
}

/// Accepts the case and stops its execution at `point`.
pub async fn crashed_call(world: &World, case: &Case, point: Point) -> (Uuid, Arc<Hooks>) {
    let id = case.accept(world, "crashed").await;
    let hooks = crash(world, point).await;
    (id, hooks)
}

/// A commit on top of `from` that someone else puts on the branch.
pub fn move_branch(world: &World, branch: &str, from: &str) -> String {
    let dir = world.github.repo_dir(REPO);
    let tree = format!("{from}^{{tree}}");
    let sha = git(&dir, &["commit-tree", &tree, "-p", from, "-m", "outside"]);
    git(&dir, &["update-ref", &format!("refs/heads/{branch}"), &sha]);
    sha
}

async fn pull_request_token(world: &World) -> InstallationToken {
    world
        .client()
        .installation_token(REPO, &Permissions::from([("pull_requests", "write")]))
        .await
        .expect("a token")
}

/// Someone else edits the title, one second later.
pub async fn edit_title(world: &World, number: i32, title: &str) {
    world.advance(1);
    let token = pull_request_token(world).await;
    let patch = PullRequestPatch {
        title: Some(title),
        body: None,
    };
    world
        .client()
        .update_pull_request(&token, number, &patch)
        .await
        .expect("edit the pull request");
}

/// Someone else opens a pull request for the branch.
pub async fn open_foreign(world: &World, head: &str, base: &str) {
    world.advance(1);
    let token = pull_request_token(world).await;
    let new = NewPullRequest {
        head,
        base,
        title: "Someone else",
        body: "Not ours.",
    };
    world
        .client()
        .create_pull_request(&token, &new)
        .await
        .expect("open a pull request");
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpRow {
    pub id: Uuid,
    pub step_id: Uuid,
    pub key: String,
    pub kind: String,
    pub expected: Option<String>,
    pub state: String,
    pub count: i32,
    pub blocked_reason: Option<String>,
    pub request: Value,
    pub result: Option<Value>,
    pub unverifiable_reported: bool,
    pub updated_at: DateTime<Utc>,
}

pub async fn operations(world: &World) -> Vec<OpRow> {
    sqlx::query(
        "SELECT id,step_id,operation_key,kind,expected_resource_revision,state::text AS state,\
         dispatch_count,blocked_reason,request,result,unverifiable_reported,updated_at \
         FROM olympus.operation ORDER BY created_at,id",
    )
    .fetch_all(&world.db.admin)
    .await
    .expect("read operations")
    .iter()
    .map(|row| OpRow {
        id: row.get("id"),
        step_id: row.get("step_id"),
        key: row.get("operation_key"),
        kind: row.get("kind"),
        expected: row.get("expected_resource_revision"),
        state: row.get("state"),
        count: row.get("dispatch_count"),
        blocked_reason: row.get("blocked_reason"),
        request: row.get("request"),
        result: row.get("result"),
        unverifiable_reported: row.get("unverifiable_reported"),
        updated_at: row.get("updated_at"),
    })
    .collect()
}

/// The one row of `key`.
pub async fn operation(world: &World, key: &str) -> OpRow {
    let mut rows: Vec<OpRow> = operations(world)
        .await
        .into_iter()
        .filter(|row| row.key == key)
        .collect();
    assert_eq!(rows.len(), 1, "rows of {key}: {rows:?}");
    rows.remove(0)
}

pub async fn has_operation(world: &World, key: &str) -> bool {
    operations(world).await.iter().any(|row| row.key == key)
}

pub async fn operation_id(world: &World, call: Uuid) -> Option<Uuid> {
    sqlx::query_scalar("SELECT operation_id FROM olympus.tool_call WHERE id = $1")
        .bind(call)
        .fetch_one(&world.db.admin)
        .await
        .expect("read the operation of the call")
}

/// `(severity, summary, detail)` of the findings of `kind`.
pub async fn findings(world: &World, kind: &str) -> Vec<(String, String, Value)> {
    sqlx::query_as(
        "SELECT severity::text, summary, detail FROM olympus.finding WHERE kind = $1 \
         ORDER BY created_at, id",
    )
    .bind(kind)
    .fetch_all(&world.db.admin)
    .await
    .expect("read findings")
}

/// The one finding of a blocked operation.
pub async fn assert_finding(world: &World, case: &Case, reason: &str) {
    let found = findings(world, reason).await;
    assert_eq!(
        found,
        [(
            "blocking".to_owned(),
            "tool operation blocked".to_owned(),
            json!({"operation_key": case.key(world),
                   "operation": case.operation.kind().as_str(),
                   "repository": REPO}),
        )],
        "{reason}"
    );
}

/// Every `operation` and `tool_call` row, and the number of findings.
pub async fn snapshot(world: &World) -> (Vec<String>, Vec<String>, i64) {
    let mut tables = Vec::new();
    for table in ["operation", "tool_call"] {
        let rows: Vec<String> = sqlx::query_scalar(&format!(
            "SELECT to_jsonb(t)::text FROM olympus.{table} t ORDER BY id"
        ))
        .fetch_all(&world.db.admin)
        .await
        .expect("read a table");
        tables.push(rows);
    }
    let findings = world.count("SELECT count(*) FROM olympus.finding").await;
    let calls = tables.pop().expect("calls");
    (tables.pop().expect("operations"), calls, findings)
}
