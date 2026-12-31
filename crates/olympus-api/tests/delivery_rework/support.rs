//! The world of the agent delivery tests: the T5 world, a run of the published agent delivery
//! workflow per case, the real PostgreSQL ports, the fake cluster of `cluster.rs`, a scripted
//! check runner and port wrappers that stop the code under test at a chosen point.
//!
//! Every step is driven as the `Dispatcher` does it: a `join` is committed by the driver, an
//! `operation` is reserved first, and T6's `ToolWorker` performs the accepted calls meanwhile.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::Duration,
};

use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::TimeDelta;
use olympus_app::{
    agent_jobs::{
        JobPace, JobRunner,
        ports::{JobAdmin, NewGrant},
    },
    artifacts::{ArtifactCatalog, store::ArtifactStore},
    delivery::{
        DeliveryPorts, DeliverySettings, DeliverySteps, StepHandler, StepOutcome,
        ports::DeliveryAdmin,
    },
    execution::{Claim, StepEngine, WorkQueue},
    profiles::RoleProfiles,
    tools::{PullRequestReconciler, RECONCILE_EVERY, ToolWorker, ToolWorkerSettings},
    verification::{
        VerificationPorts, VerificationService,
        ports::{CheckRequest, CheckRunner, CheckRunnerError},
    },
    worktrees::{
        ports::{RoleBranches, WorktreeRepository},
        roles::{HeadLimits, RoleWorktree, RoleWorktreeSpec, RoleWorktrees},
    },
};
use olympus_blobstore::PvcStore;
use olympus_domain::{
    agent_contract::{ClientKind, Effort, ToolName},
    agent_token::AgentTokenKey,
    domain::actor::Actor,
    evidence::{CheckReport, CheckResult, ExitKind},
    ids::{ProjectId, RunId, TaskId},
    profiles::{FailoverPolicy, NewProfile, ProfileBudget},
    redact::Redactor,
    storage::claims::{ClaimConfig, ClaimRef},
    workflow::{
        roles::Role,
        scope::ScopeRules,
        step_result::{CommitOutcome, StepReceipt, StepResult},
    },
};
use olympus_integrations::{delivery_sources::GitRunSources, worktrees::GitWorktrees};
use olympus_postgres::{
    PgArtifactCatalog, PgExecution,
    agent::PgAttemptRecords,
    agent_jobs::{PgJobAdmin, PgJobLedger},
    delivery::{PgDeliveryAdmin, PgDeliveryLedger},
    evidence::PgVerificationLedger,
    profiles::PgRoleProfiles,
    tools::{PgPullRequests, PgToolLedger},
    usage::PgUsageLedger,
    workflow::{
        attempt_pin::PgAttemptInputs,
        context_pack::PgBriefLedger,
        role_branch::PgRoleBranches,
        start_run::{RequestKey, StartRunCommand, start_run},
    },
};
use serde_json::{Value, json};
use sqlx::Row;
use tempfile::TempDir;
use tokio::{
    sync::{Semaphore, SemaphorePermit, watch},
    task::JoinHandle,
};
use uuid::Uuid;

#[path = "../scoped_tools/support.rs"]
#[allow(dead_code)]
pub(crate) mod world;

pub use world::{OTHER_REPO, REPO, World, actor, git};

pub use crate::faults::{Faults, Profile, stop_at};
use crate::{
    cluster::FakeCluster,
    faults::{Branches, Ci, Inputs, Ledger, Profiles, Records, Sources, Store, Usage},
};

pub const COMMANDS: [&str; 2] = ["cargo test", "cargo clippy"];
pub const RUNNER: &str = "fixture-runner";
pub const MODEL: &str = "claude-sonnet-5";
pub const DEVELOPER_PATH: &str = "src/feature.rs";
pub const QA_PATH: &str = "tests/acceptance/feature.rs";
pub const NAMESPACE: &str = "olympus-agents";
pub const ROLES: [Role; 5] = [
    Role::Explorer,
    Role::Analyst,
    Role::Developer,
    Role::Qa,
    Role::Oracle,
];
const LEASE_MS: i64 = 600_000;
/// Real time. The waits of the steps are on the `ManualClock`, so a defect would hang them.
const DEADLINE: Duration = Duration::from_secs(120);

/// `work`, or a failure that says what did not end.
pub async fn within<T>(what: &str, work: impl Future<Output = T>) -> T {
    tokio::time::timeout(DEADLINE, work)
        .await
        .unwrap_or_else(|_| panic!("{what} did not end within {DEADLINE:?}"))
}

/// Each world holds database connections, and the application role has few of them.
static WORLDS: Semaphore = Semaphore::const_new(3);

/// Answers every check with the queued exit of the last command, else with a pass.
#[derive(Default)]
pub struct ScriptedRunner {
    failures: Mutex<Vec<ExitKind>>,
    errors: AtomicU32,
    runs: AtomicU32,
    too_large: AtomicBool,
}

impl ScriptedRunner {
    /// The next request finds the commit too large for a bundle.
    pub fn too_large_next(&self) {
        self.too_large.store(true, Ordering::SeqCst);
    }

    pub fn fail_next(&self, exit: ExitKind) {
        self.failures.lock().expect("failures").push(exit);
    }

    /// The next `times` requests find no runner.
    pub fn unavailable(&self, times: u32) {
        self.errors.store(times, Ordering::SeqCst);
    }

    /// The check runs that were asked for.
    pub fn runs(&self) -> u32 {
        self.runs.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl CheckRunner for ScriptedRunner {
    async fn run(&self, request: &CheckRequest) -> Result<CheckReport, CheckRunnerError> {
        self.runs.fetch_add(1, Ordering::SeqCst);
        if self.too_large.swap(false, Ordering::SeqCst) {
            return Err(CheckRunnerError::BundleTooLarge);
        }
        let gone = self
            .errors
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                left.checked_sub(1)
            });
        if gone.is_ok() {
            return Err(CheckRunnerError::Unavailable("no runner".into()));
        }
        let failure = self.failures.lock().expect("failures").pop();
        let mut results: Vec<CheckResult> = request
            .commands
            .iter()
            .map(|command| CheckResult {
                command: command.clone(),
                exit_kind: ExitKind::Ok,
                exit_code: Some(0),
                duration_ms: 5,
                stdout_tail: String::new(),
                stderr_tail: String::new(),
                skipped_tests: Vec::new(),
            })
            .collect();
        if let (Some(exit), Some(last)) = (failure, results.last_mut()) {
            last.exit_kind = exit;
            last.exit_code = Some(1);
        }
        Ok(CheckReport {
            environment: RUNNER.to_owned(),
            results,
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Run {
    pub id: RunId,
    pub task_id: TaskId,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub kind: String,
    pub severity: String,
    pub summary: String,
    pub detail: Value,
    pub attempt_id: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepRow {
    pub status: String,
    /// `max_attempts - attempt_count`: a deferral keeps it.
    pub attempts_left: i32,
}

/// What differs from the standard ports in one construction.
#[derive(Debug, Clone, Copy, Default)]
pub struct Limits {
    pub head: Option<HeadLimits>,
    pub bundle_max_bytes: Option<u64>,
}

/// The running tool worker.
struct Worker {
    stop: watch::Sender<bool>,
    handle: JoinHandle<()>,
}

pub struct Delivery {
    pub world: World,
    pub cluster: Arc<FakeCluster>,
    pub runner: Arc<ScriptedRunner>,
    pub faults: Arc<Faults>,
    pub catalog: Arc<PgArtifactCatalog>,
    pub store: Arc<PvcStore>,
    runs: AtomicU32,
    scratch: TempDir,
    worker: Mutex<Option<Worker>>,
    _permit: SemaphorePermit<'static>,
}

fn claim_config() -> ClaimConfig {
    ClaimConfig {
        lease_ms: LEASE_MS,
        ..Default::default()
    }
}

impl Delivery {
    pub async fn new() -> Self {
        let permit = WORLDS.acquire().await.expect("a world permit");
        let world = World::new().await;
        sqlx::query("UPDATE olympus.capacity SET max_active = 1000")
            .execute(&world.db.admin)
            .await
            .expect("raise the capacity");
        let scratch = TempDir::new().expect("scratch directory");
        let artifact_root = scratch.path().join("artifacts");
        let store = Arc::new(
            PvcStore::open(artifact_root.clone())
                .await
                .expect("artifact store"),
        );
        let catalog = Arc::new(PgArtifactCatalog::new(world.db.app.clone()));
        let cluster = Arc::new(FakeCluster::new(
            catalog.clone(),
            store.clone(),
            artifact_root,
            world.clock.clone(),
        ));
        let delivery = Self {
            cluster,
            runner: Arc::default(),
            faults: Arc::default(),
            catalog,
            store,
            runs: AtomicU32::new(0),
            scratch,
            worker: Mutex::default(),
            world,
            _permit: permit,
        };
        delivery.set_up().await;
        // Recovery and reconciliation run once, before there is anything to read.
        delivery.start_worker(Duration::from_secs(3600));
        delivery
    }

    /// T6's worker, as a process of its own would run beside the orchestrator.
    pub fn start_worker(&self, maintenance_every: Duration) {
        let records = Arc::new(PgPullRequests::new(
            self.world.db.app.clone(),
            self.world.clock.clone(),
        ));
        let reconciler = PullRequestReconciler::new(
            records,
            self.world.client(),
            self.world.clock.clone(),
            RECONCILE_EVERY,
        );
        let settings = ToolWorkerSettings {
            idle: Duration::from_millis(20),
            maintenance_every,
            batch: 50,
        };
        let worker = ToolWorker::new(self.world.executor(), reconciler, settings);
        let (stop, stopped) = watch::channel(false);
        let handle = tokio::spawn(async move { worker.run(stopped).await });
        *self.worker.lock().expect("worker") = Some(Worker { stop, handle });
    }

    /// Returns after the worker finished the call that it performs.
    pub async fn stop_worker(&self) {
        let worker = self.worker.lock().expect("worker").take();
        if let Some(worker) = worker {
            worker.stop.send(true).expect("the worker listens");
            within("the tool worker", worker.handle)
                .await
                .expect("the worker ends");
        }
    }

    /// What an operator sets up before a project can use the agent delivery.
    async fn set_up(&self) {
        let (pool, clock) = (self.world.db.app.clone(), self.world.clock.clone());
        let admin = PgDeliveryAdmin::new(pool.clone(), clock.clone());
        admin
            .publish_agent_workflow(&actor(), &self.world.slug)
            .await
            .expect("publish the workflow");
        admin
            .set_repository(
                &actor(),
                &self.world.slug,
                world::REPO,
                "candidate-build.yml",
                None,
            )
            .await
            .expect("set the repository");
        let profiles = PgRoleProfiles::new(pool.clone(), clock.clone());
        let jobs = PgJobAdmin::new(pool, clock);
        for role in ROLES {
            let mut tools = vec![ToolName::Read, ToolName::Search];
            if matches!(role, Role::Developer | Role::Qa) {
                tools.extend([ToolName::Edit, ToolName::Test]);
            }
            let profile = NewProfile {
                project_id: self.project(),
                role,
                profile_key: role.as_str().to_owned(),
                client: ClientKind::ClaudeCode,
                model: MODEL.to_owned(),
                effort: Some(Effort::Medium),
                instructions: profile_instructions(role),
                tools,
                budget: ProfileBudget {
                    max_turns: 40,
                    max_tokens: None,
                    max_wall_ms: 600_000,
                    max_run_tokens: None,
                },
                failover: FailoverPolicy::default(),
            };
            profiles
                .publish(&actor(), profile)
                .await
                .expect("publish a profile");
            jobs.publish_allowlist(
                &actor(),
                self.project(),
                role,
                vec!["api.anthropic.com".to_owned()],
            )
            .await
            .expect("publish an allowlist");
        }
        sqlx::query(
            "INSERT INTO olympus.provider_account (id, project_id, name, client, billing_mode, \
             concurrency_limit, secret_ref, created_at, updated_at) \
             VALUES ($1, $2, 'main', 'claude_code', 'subscription', 1, \
             'olympus-provider-main', $3, $3)",
        )
        .bind(Uuid::now_v7())
        .bind(self.project().as_uuid())
        .bind(self.world.now())
        .execute(&self.world.db.admin)
        .await
        .expect("insert the account");
        self.grant(&ROLES).await;
        self.seed_release_target().await;
    }

    pub fn project(&self) -> ProjectId {
        self.world.developer.project_id
    }

    /// Issues a grant that is newer than every earlier one.
    pub async fn grant(&self, roles: &[Role]) -> Uuid {
        self.world.advance(1);
        PgJobAdmin::new(self.world.db.app.clone(), self.world.clock.clone())
            .issue_grant(
                &actor(),
                NewGrant {
                    project_id: self.project(),
                    namespace: NAMESPACE.to_owned(),
                    roles: roles.to_vec(),
                    expires_at: self.world.now() + TimeDelta::days(30),
                },
            )
            .await
            .expect("issue a grant")
    }

    pub async fn revoke_grants(&self) {
        sqlx::query("UPDATE olympus.execution_grant SET revoked_at = $1 WHERE revoked_at IS NULL")
            .bind(self.world.now())
            .execute(&self.world.db.admin)
            .await
            .expect("revoke the grants");
    }

    /// A new task of the project and a run of it on the agent delivery workflow.
    pub async fn start_run(&self) -> Run {
        self.start_run_titled("Add the feature").await
    }

    pub async fn start_run_titled(&self, title: &str) -> Run {
        self.start_run_with(title, None).await
    }

    /// A run whose budget limits money to this amount.
    pub async fn start_run_costing(&self, max_cost_usd_micros: u64) -> Run {
        self.start_run_with("Add the feature", Some(max_cost_usd_micros))
            .await
    }

    async fn start_run_with(&self, title: &str, max_cost_usd_micros: Option<u64>) -> Run {
        let number = self.runs.fetch_add(1, Ordering::SeqCst) + 2;
        let task = olympus_testkit::fixtures::insert_task(
            &self.world.db,
            self.project(),
            &format!("FIXTURE-{number}"),
            title,
        )
        .await;
        let command = StartRunCommand {
            project_id: self.project(),
            request_key: RequestKey::try_from(format!("delivery-{number}").as_str())
                .expect("a request key"),
            task_id: task.id,
            expected_task_revision: 1,
            workflow_key: "default".to_owned(),
            expected_workflow_revision: None,
            source_revision: self.world.main.clone(),
            role_policy: serde_json::from_value(json!({"schema_version": 1, "roles": {}}))
                .expect("a role policy"),
            budget: serde_json::from_value(json!({
                "schema_version": 1,
                "max_wall_clock_ms": 14_400_000,
                "max_attempts_per_step": 3,
                "max_cost_usd_micros": max_cost_usd_micros
            }))
            .expect("a budget"),
            route: serde_json::from_value(json!({
                "schema_version": 1,
                "kind": "production_only",
                "targets": ["production"]
            }))
            .expect("a route"),
            actor: Actor::System,
        };
        let run = start_run(&self.world.db.app, self.world.clock.as_ref(), command)
            .await
            .expect("start the run")
            .run
            .id;
        Run {
            id: run,
            task_id: task.id,
        }
    }

    pub fn roles(&self) -> Arc<dyn RoleBranches> {
        Arc::new(Branches {
            real: PgRoleBranches::new(self.world.db.app.clone(), self.world.clock.clone()),
            faults: self.faults.clone(),
        })
    }

    fn role_worktrees(&self, limits: Limits) -> RoleWorktrees {
        let mut settings = self.world.settings.clone();
        if let Some(bytes) = limits.bundle_max_bytes {
            settings.bundle_max_bytes = bytes;
        }
        let git: Arc<dyn WorktreeRepository> = Arc::new(GitWorktrees::new(&settings));
        let worktrees = RoleWorktrees::new(self.roles(), git);
        match limits.head {
            Some(head) => worktrees.with_head_limits(head),
            None => worktrees,
        }
    }

    pub fn verification(&self) -> VerificationService {
        let (pool, clock) = (self.world.db.app.clone(), self.world.clock.clone());
        let git: Arc<dyn WorktreeRepository> = Arc::new(GitWorktrees::new(&self.world.settings));
        let ports = VerificationPorts {
            ledger: Arc::new(PgVerificationLedger::new(pool.clone(), clock.clone())),
            roles: self.roles(),
            worktrees: Arc::new(self.role_worktrees(Limits::default())),
            git,
            composition: Arc::new(GitWorktrees::new(&self.world.settings)),
            catalog: self.catalog.clone(),
            store: self.store.clone(),
            runner: self.runner.clone(),
            tools: Arc::new(PgToolLedger::new(pool, clock.clone())),
        };
        let redactor = Redactor {
            registry: self.world.registry.clone(),
        };
        VerificationService::new(ports, ScopeRules::default_acceptance(), redactor, clock)
    }

    /// Fresh ports, as a restarted orchestrator has them. The cluster and the database stay.
    pub fn ports(&self, limits: Limits) -> DeliveryPorts {
        let (pool, clock) = (self.world.db.app.clone(), self.world.clock.clone());
        let job_ledger = Arc::new(PgJobLedger::new(pool.clone(), clock.clone()));
        let key = AgentTokenKey::from_base64(&STANDARD.encode([42; 32])).expect("a key");
        let jobs = JobRunner::new(
            job_ledger.clone(),
            self.cluster.clone(),
            clock.clone(),
            key,
            actor(),
        )
        .with_pace(JobPace {
            poll: Duration::from_millis(10),
            submit_tries: 3,
            gone_polls: 3,
        });
        let catalog: Arc<dyn ArtifactCatalog> = self.catalog.clone();
        let store: Arc<dyn ArtifactStore> = Arc::new(Store {
            real: self.store.clone(),
            faults: self.faults.clone(),
        });
        DeliveryPorts {
            gates: Arc::new(PgDeliveryLedger::new(pool.clone(), clock.clone())),
            ci: Arc::new(Ci {
                real: PgDeliveryLedger::new(pool.clone(), clock.clone()),
                faults: self.faults.clone(),
            }),
            tools: Arc::new(self.world.executor()),
            tool_ledger: Arc::new(self.world.ledger()),
            github: self.world.client(),
            agents: Arc::new(Ledger {
                real: PgDeliveryLedger::new(pool.clone(), clock.clone()),
                faults: self.faults.clone(),
            }),
            sources: Arc::new(Sources {
                real: GitRunSources::new(
                    self.world.settings.repo_cache.clone(),
                    self.scratch_root(),
                ),
                faults: self.faults.clone(),
            }),
            roles: Arc::new(self.role_worktrees(limits)),
            verification: Arc::new(self.verification()),
            inputs: Arc::new(Inputs {
                real: PgAttemptInputs::new(pool.clone(), clock.clone()),
                faults: self.faults.clone(),
            }),
            briefs: Arc::new(PgBriefLedger::new(pool.clone(), clock.clone())),
            profiles: Arc::new(Profiles {
                real: PgRoleProfiles::new(pool.clone(), clock.clone()),
                faults: self.faults.clone(),
            }),
            usage: Arc::new(Usage {
                real: PgUsageLedger::new(pool.clone(), clock.clone()),
                faults: self.faults.clone(),
            }),
            records: Arc::new(Records {
                real: PgAttemptRecords::new(pool, clock),
                faults: self.faults.clone(),
            }),
            jobs: Arc::new(jobs),
            job_ledger,
            catalog,
            store,
            candidate: self.candidate_ports(),
        }
    }

    /// The scratch directory of the sources. No test creates it.
    pub fn scratch_root(&self) -> PathBuf {
        self.scratch.path().join("sources")
    }

    pub fn steps_with(&self, limits: Limits) -> DeliverySteps {
        let settings = DeliverySettings {
            tool_wait: Duration::from_secs(60),
            tool_poll: Duration::from_millis(20),
            ci_timeout: Duration::from_secs(1800),
            merge_timeout: Duration::from_secs(1800),
            owner_merge_timeout: Duration::from_secs(604_800),
            candidate_timeout: Duration::from_secs(3600),
        };
        let redactor = Redactor {
            registry: self.world.registry.clone(),
        };
        DeliverySteps::new(
            self.ports(limits),
            settings,
            redactor,
            self.world.clock.clone(),
        )
    }

    pub async fn handle(&self, claim: &Claim) -> StepOutcome {
        self.handle_with(Limits::default(), claim).await
    }

    pub async fn handle_with(&self, limits: Limits, claim: &Claim) -> StepOutcome {
        let steps = self.steps_with(limits);
        let what = format!("the step {}", claim.node_key);
        within(&what, steps.handle(claim)).await
    }

    pub fn queue(&self) -> PgExecution {
        PgExecution::new(self.world.db.app.clone(), self.world.clock.clone())
    }

    /// The next claim of the run. Time passes while nothing of it is ready, for retry delays.
    pub async fn claim(&self, run: Run) -> Claim {
        let queue = self.queue();
        for _ in 0..40 {
            while let Some(claim) = queue
                .claim_next("t8-test", &claim_config())
                .await
                .expect("claim")
            {
                if claim.run_id == run.id {
                    return claim;
                }
            }
            self.world.advance(15);
            // A claim skips a locked run. Give its holder real time to let go.
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the run has no step to claim");
    }

    /// Whether nothing of the run can be claimed, also after the retry delays.
    pub async fn assert_nothing_to_claim(&self, run: Run) {
        self.world.advance(61);
        let ready = self
            .count_of(
                run,
                "SELECT count(*) FROM olympus.step s JOIN olympus.run r ON r.id = s.run_id \
                 WHERE s.run_id = $1 AND s.status = 'ready' AND r.status = 'running'",
            )
            .await;
        assert_eq!(ready, 0, "a step of the run can still be claimed");
    }

    pub async fn commit(&self, claim: &Claim, result: StepResult) -> CommitOutcome {
        let receipt = StepReceipt {
            claim: ClaimRef {
                step_id: claim.step_id,
                fencing_token: claim.fencing_token,
            },
            result,
            artifacts: vec![],
            detail: json!({}),
        };
        self.queue()
            .commit_result(&Actor::Orchestrator(claim.worker_id.clone()), receipt)
            .await
            .expect("commit")
    }

    /// Handles the claim and commits what came out, as the `Dispatcher` does.
    pub async fn step(&self, claim: &Claim) -> StepOutcome {
        let outcome = self.handle(claim).await;
        self.commit_outcome(claim, &outcome).await;
        outcome
    }

    pub async fn commit_outcome(&self, claim: &Claim, outcome: &StepOutcome) -> CommitOutcome {
        let receipt = StepReceipt {
            claim: ClaimRef {
                step_id: claim.step_id,
                fencing_token: claim.fencing_token,
            },
            result: outcome.result.clone(),
            artifacts: outcome.artifacts.clone(),
            detail: outcome.detail.clone(),
        };
        self.queue()
            .commit_result(&Actor::Orchestrator(claim.worker_id.clone()), receipt)
            .await
            .expect("commit")
    }

    /// What the `Dispatcher` does with a claim: it commits a `join` itself and reserves an
    /// `operation` before the handler runs it.
    pub async fn step_as_dispatched(&self, claim: &Claim) -> StepOutcome {
        if claim.node_key == "join_dev_qa" {
            let outcome = StepOutcome {
                result: StepResult::Succeeded,
                artifacts: vec![],
                detail: json!({}),
            };
            self.commit(claim, StepResult::Succeeded).await;
            return outcome;
        }
        self.reserve(claim).await;
        self.step(claim).await
    }

    pub async fn reserve(&self, claim: &Claim) {
        if matches!(
            claim.node_key.as_str(),
            "paired_verify" | "ci" | "merge" | "candidate" | "deploy"
        ) {
            self.queue()
                .reserve_operation(claim)
                .await
                .expect("reserve the operation");
        }
    }

    /// Drives a claimed step to success. A `ci` step passes with a green run and check, a
    /// `merge` step with automatic merge on and a `candidate` step with recorded build evidence.
    pub async fn complete(&self, claim: &Claim) {
        match claim.node_key.as_str() {
            "ci" => self.pass_ci(claim).await,
            "merge" => self.pass_merge(claim).await,
            "candidate" => self.pass_candidate(claim).await,
            node => {
                let expected = match node {
                    "gate_implementation" | "gate_tests" | "ci_gate" => StepResult::GatePassed,
                    _ => StepResult::Succeeded,
                };
                let outcome = self.step_as_dispatched(claim).await;
                assert_eq!(outcome.result, expected, "{node}");
            }
        }
    }

    /// Completes the steps before `node` and returns the claim of `node`. Not for `developer`
    /// and `qa`, which are ready together: use `parallel`.
    pub async fn claim_step(&self, run: Run, node: &str) -> Claim {
        for _ in 0..20 {
            let claim = self.claim(run).await;
            if claim.node_key == node {
                return claim;
            }
            self.complete(&claim).await;
        }
        panic!("{node} was not reached");
    }

    /// Completes `context` and `analysis` and returns the claims of `developer` and `qa`.
    pub async fn parallel(&self, run: Run) -> (Claim, Claim) {
        for node in ["context", "analysis"] {
            let claim = self.claim(run).await;
            assert_eq!(claim.node_key, node);
            self.complete(&claim).await;
        }
        let first = self.claim(run).await;
        let second = self.claim(run).await;
        match (first.node_key.as_str(), second.node_key.as_str()) {
            ("developer", "qa") => (first, second),
            ("qa", "developer") => (second, first),
            other => panic!("not the parallel steps: {other:?}"),
        }
    }

    /// The claim of `developer`, with `qa` done, so that the account is free.
    pub async fn developer_claim(&self, run: Run) -> Claim {
        let (developer, qa) = self.parallel(run).await;
        self.complete(&qa).await;
        developer
    }

    /// The process that held a claim is gone: its lease ends and the step is ready again.
    pub async fn lose_leases(&self) {
        self.world.advance(601);
        let config = ClaimConfig {
            reclaim_batch: 100,
            ..claim_config()
        };
        // The reclaim skips a run that the tool worker holds locked, so one pass can miss the
        // lease. The periodic reclaim of the orchestrator comes back to it, and so does this.
        let expired = async {
            loop {
                self.queue()
                    .reclaim_expired("t8-test", &config)
                    .await
                    .expect("reclaim");
                let held: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM olympus.step \
                     WHERE status = 'claimed' AND lease_expires_at <= $1",
                )
                .bind(olympus_domain::clock::Clock::now(self.world.clock.as_ref()))
                .fetch_one(&self.world.db.admin)
                .await
                .expect("count the expired leases");
                if held == 0 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        within("the reclaim of the expired leases", expired).await;
    }

    /// The Jobs that the cluster accepted for a role of the run.
    pub fn jobs(&self, run: Run, role: Role) -> usize {
        self.cluster.seen(run.id, role).len()
    }

    pub fn all_jobs(&self, run: Run) -> usize {
        ROLES.iter().map(|role| self.jobs(run, *role)).sum()
    }

    async fn count_of(&self, run: Run, sql: &str) -> i64 {
        sqlx::query_scalar(sql)
            .bind(run.id.as_uuid())
            .fetch_one(&self.world.db.admin)
            .await
            .expect("count rows")
    }

    /// The outcomes of the Job rows of a role, oldest first; `open` for an unfinished one.
    pub async fn job_rows(&self, run: Run, role: Role) -> Vec<String> {
        sqlx::query_scalar(
            "SELECT COALESCE(outcome, 'open') FROM olympus.agent_job \
             WHERE run_id = $1 AND role = $2 ORDER BY created_at, attempt_id",
        )
        .bind(run.id.as_uuid())
        .bind(role.as_str())
        .fetch_all(&self.world.db.admin)
        .await
        .expect("read the Jobs")
    }

    pub async fn run_state(&self, run: Run) -> (String, Option<String>) {
        sqlx::query_as("SELECT status::text, status_reason FROM olympus.run WHERE id = $1")
            .bind(run.id.as_uuid())
            .fetch_one(&self.world.db.admin)
            .await
            .expect("read the run")
    }

    pub async fn step_row(&self, claim: &Claim) -> StepRow {
        let row = sqlx::query(
            "SELECT status::text AS status, max_attempts - attempt_count AS left_over \
             FROM olympus.step WHERE id = $1",
        )
        .bind(claim.step_id.as_uuid())
        .fetch_one(&self.world.db.admin)
        .await
        .expect("read the step");
        StepRow {
            status: row.get("status"),
            attempts_left: row.get("left_over"),
        }
    }

    pub async fn findings(&self, run: Run) -> Vec<Finding> {
        sqlx::query(
            "SELECT kind, severity::text AS severity, summary, detail, attempt_id \
             FROM olympus.finding WHERE run_id = $1 ORDER BY created_at, id",
        )
        .bind(run.id.as_uuid())
        .fetch_all(&self.world.db.admin)
        .await
        .expect("read findings")
        .iter()
        .map(|row| Finding {
            kind: row.get("kind"),
            severity: row.get("severity"),
            summary: row.get("summary"),
            detail: row.get("detail"),
            attempt_id: row.get("attempt_id"),
        })
        .collect()
    }

    /// The findings that an agent reported.
    pub async fn agent_findings(&self, run: Run) -> Vec<Finding> {
        self.findings(run)
            .await
            .into_iter()
            .filter(|finding| finding.detail.get("agent").is_some())
            .collect()
    }

    /// The recorded heads of a role, oldest first.
    pub async fn heads(&self, run: Run, role: Role) -> Vec<String> {
        sqlx::query_scalar(
            "SELECT h.head_sha FROM olympus.role_branch_head h \
             JOIN olympus.role_branch b ON b.id = h.role_branch_id \
             WHERE b.run_id = $1 AND b.role = $2 ORDER BY h.seq",
        )
        .bind(run.id.as_uuid())
        .bind(role.as_str())
        .fetch_all(&self.world.db.admin)
        .await
        .expect("read the heads")
    }

    /// Where the role branch points in the mirror.
    pub async fn branch_tip(&self, run: Run, role: Role) -> String {
        let branch: String = sqlx::query_scalar(
            "SELECT branch FROM olympus.role_branch WHERE run_id = $1 AND role = $2",
        )
        .bind(run.id.as_uuid())
        .bind(role.as_str())
        .fetch_one(&self.world.db.admin)
        .await
        .expect("read the branch");
        git(
            &self.world.mirror_dir(),
            &["rev-parse", &format!("refs/heads/{branch}")],
        )
    }

    /// The worktree of a role of the run, made as a step makes it.
    pub async fn worktree(&self, run: Run, role: Role) -> RoleWorktree {
        self.role_worktrees(Limits::default())
            .create(
                &actor(),
                &RoleWorktreeSpec {
                    project_id: self.project(),
                    run_id: run.id,
                    role,
                    base_revision: self.world.main.clone(),
                },
            )
            .await
            .expect("a worktree")
    }

    pub async fn record_head(&self, worktree: &RoleWorktree) {
        self.role_worktrees(Limits::default())
            .record_head(&actor(), worktree, &ScopeRules::default_acceptance())
            .await
            .expect("record the head");
    }
}

/// Commits one file in a worktree and returns the commit.
pub fn commit_file(dir: &Path, path: &str, content: &str) -> String {
    let target = dir.join(path);
    std::fs::create_dir_all(target.parent().expect("a parent")).expect("create a directory");
    std::fs::write(target, content).expect("write a file");
    git(dir, &["add", "--all", "--force"]);
    git(dir, &["commit", "--quiet", "--message", "role work"]);
    git(dir, &["rev-parse", "HEAD"])
}

pub fn profile_instructions(role: Role) -> String {
    format!("Do the work of the {}.", role.as_str())
}

/// The result of a step that is blocked for `kind`.
pub fn blocked(kind: &str) -> StepResult {
    StepResult::Rejected {
        reason: kind.to_owned(),
    }
}
