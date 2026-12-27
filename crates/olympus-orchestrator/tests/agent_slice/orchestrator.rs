//! One orchestrator of the fixture: the real worker with the delivery steps over PostgreSQL and
//! a tool worker beside it. It keeps nothing that is not in PostgreSQL, the artifact root or the
//! work directory, so it can be stopped and started again.

use std::{sync::Arc, time::Duration};

use olympus_app::{
    agent_jobs::{JobPace, JobRunner},
    delivery::{DeliveryPorts, DeliverySettings, DeliverySteps, candidate::CandidatePorts},
    tools::{
        PullRequestReconciler, RECONCILE_EVERY, ToolExecutor, ToolPorts, ToolWorker,
        ToolWorkerSettings,
    },
    verification::{VerificationPorts, VerificationService},
    worktrees::{
        ports::{RoleBranches, WorktreeRepository},
        roles::RoleWorktrees,
    },
};
use olympus_domain::{
    agent_token::AgentTokenKey,
    domain::actor::Actor,
    redact::{Redactor, SecretRegistry},
    workflow::scope::ScopeRules,
};
use olympus_integrations::{
    delivery_sources::GitRunSources,
    github::{GitCliRemote, GithubApp, GithubEndpoints, HttpGithub, TokenMinter},
    settings::WorktreeSettings,
    worktrees::GitWorktrees,
};
use olympus_orchestrator::{
    delivery::DeliveryExecutor,
    wiring,
    worker::{self, WorkerSettings},
};
use olympus_orchestrator::{
    dispatch::StepExecutor,
    release::{
        Release,
        deploy::{DEPLOY_WAIT_MS, DeployExecutor},
    },
};
use olympus_platform::clock::SystemClock;
use olympus_postgres::release::PgReleaseApproval;
use olympus_postgres::{
    PgArtifactCatalog,
    agent::PgAttemptRecords,
    agent_jobs::PgJobLedger,
    delivery::PgDeliveryLedger,
    evidence::PgVerificationLedger,
    profiles::PgRoleProfiles,
    release::PgReleaseEvidence,
    storage::{pool, settings::DbSettings},
    tools::{PgPullRequests, PgToolLedger},
    usage::PgUsageLedger,
    workflow::{
        attempt_pin::PgAttemptInputs, context_pack::PgBriefLedger, role_branch::PgRoleBranches,
    },
};
use olympus_testkit::PvcStore;
use olympus_testkit::release::FakeDispatcher;
use sqlx::PgPool;
use tokio::sync::watch;

use super::{
    Dirs, REPOSITORY, SliceError, WorldInfo, checks::FixtureRunner, cluster::FixtureCluster, setup,
    world::worktree_settings,
};

/// The application role has few connections, and the worker has a pool of its own.
const POOL_MAX: u32 = 6;
const STOP_DEADLINE: Duration = Duration::from_secs(60);
const AGENT_TOKEN_KEY: &str = "KioqKioqKioqKioqKioqKioqKioqKioqKioqKioqKio=";

/// What the delivery steps and the tool worker are both built from.
struct Parts {
    pool: PgPool,
    settings: WorktreeSettings,
    endpoints: GithubEndpoints,
    github: Arc<HttpGithub>,
    redactor: Redactor,
}

fn actor() -> Actor {
    Actor::Orchestrator("agent-slice".into())
}

impl Parts {
    fn roles(&self) -> Arc<dyn RoleBranches> {
        Arc::new(PgRoleBranches::new(
            self.pool.clone(),
            Arc::new(SystemClock),
        ))
    }

    fn git(&self) -> Arc<dyn WorktreeRepository> {
        Arc::new(GitWorktrees::new(&self.settings))
    }

    fn executor(&self) -> ToolExecutor {
        let ports = ToolPorts {
            ledger: Arc::new(PgToolLedger::new(self.pool.clone(), Arc::new(SystemClock))),
            github: self.github.clone(),
            remote: Arc::new(GitCliRemote::new(self.endpoints.clone())),
            roles: self.roles(),
            git: self.git(),
        };
        ToolExecutor::new(ports, self.redactor.clone(), actor())
    }

    fn worktrees(&self) -> Arc<RoleWorktrees> {
        Arc::new(RoleWorktrees::new(self.roles(), self.git()))
    }

    fn candidate(&self) -> CandidatePorts {
        let (pool, clock) = (self.pool.clone(), Arc::new(SystemClock));
        CandidatePorts {
            ledger: Arc::new(PgDeliveryLedger::new(pool.clone(), clock.clone())),
            github: self.github.clone(),
            evidence: Arc::new(PgReleaseEvidence::new(pool, clock)),
        }
    }

    fn delivery(&self, dirs: &Dirs, store: Arc<PvcStore>) -> Result<DeliveryPorts, SliceError> {
        let (pool, clock) = (self.pool.clone(), Arc::new(SystemClock));
        let catalog = Arc::new(PgArtifactCatalog::new(pool.clone()));
        let job_ledger = Arc::new(PgJobLedger::new(pool.clone(), clock.clone()));
        let key = AgentTokenKey::from_base64(AGENT_TOKEN_KEY).map_err(setup("the token key"))?;
        let cluster = Arc::new(FixtureCluster::new(catalog.clone(), store.clone()));
        let jobs = JobRunner::new(job_ledger.clone(), cluster, clock.clone(), key, actor())
            .with_pace(JobPace {
                poll: Duration::from_millis(100),
                submit_tries: 3,
                gone_polls: 3,
            });
        let verification = VerificationPorts {
            ledger: Arc::new(PgVerificationLedger::new(pool.clone(), clock.clone())),
            roles: self.roles(),
            worktrees: self.worktrees(),
            git: self.git(),
            composition: Arc::new(GitWorktrees::new(&self.settings)),
            catalog: catalog.clone(),
            store: store.clone(),
            runner: Arc::new(FixtureRunner),
            tools: Arc::new(PgToolLedger::new(pool.clone(), clock.clone())),
        };
        let verification = VerificationService::new(
            verification,
            ScopeRules::default_acceptance(),
            self.redactor.clone(),
            clock.clone(),
        );
        Ok(DeliveryPorts {
            gates: Arc::new(PgDeliveryLedger::new(pool.clone(), clock.clone())),
            ci: Arc::new(PgDeliveryLedger::new(pool.clone(), clock.clone())),
            tools: Arc::new(self.executor()),
            tool_ledger: Arc::new(PgToolLedger::new(pool.clone(), clock.clone())),
            github: self.github.clone(),
            agents: Arc::new(PgDeliveryLedger::new(pool.clone(), clock.clone())),
            sources: Arc::new(GitRunSources::new(
                self.settings.repo_cache.clone(),
                dirs.work.join("scratch"),
            )),
            roles: self.worktrees(),
            verification: Arc::new(verification),
            inputs: Arc::new(PgAttemptInputs::new(pool.clone(), clock.clone())),
            briefs: Arc::new(PgBriefLedger::new(pool.clone(), clock.clone())),
            profiles: Arc::new(PgRoleProfiles::new(pool.clone(), clock.clone())),
            usage: Arc::new(PgUsageLedger::new(pool.clone(), clock.clone())),
            records: Arc::new(PgAttemptRecords::new(pool, clock)),
            jobs: Arc::new(jobs),
            job_ledger,
            catalog,
            store,
            candidate: self.candidate(),
        })
    }
}

fn github_client(
    endpoints: GithubEndpoints,
    app_key_pem: &str,
) -> Result<Arc<HttpGithub>, SliceError> {
    let app = GithubApp {
        app_id: 12_345,
        installation_id: 678,
        repositories: vec![REPOSITORY.into()],
    };
    let minter =
        TokenMinter::new(app, app_key_pem, Arc::new(SystemClock)).map_err(setup("the app key"))?;
    let github = HttpGithub::new(endpoints, minter).map_err(setup("the GitHub client"))?;
    Ok(Arc::new(github))
}

/// Runs until `shutdown` resolves and the running steps have ended.
pub async fn run_orchestrator(
    database_url: &str,
    dirs: &Dirs,
    info: &WorldInfo,
    app_key_pem: &str,
    shutdown: impl Future<Output = ()>,
) -> Result<(), SliceError> {
    run_with(database_url, dirs, info, app_key_pem, false, shutdown).await
}

/// [`run_orchestrator`] that also runs the deploy step, against a deploy workflow in memory
/// that someone else concludes. Only the local demo asks for it.
pub async fn run_with(
    database_url: &str,
    dirs: &Dirs,
    info: &WorldInfo,
    app_key_pem: &str,
    deploy: bool,
    shutdown: impl Future<Output = ()>,
) -> Result<(), SliceError> {
    let lookup = |name: &str| (name == "OLYMPUS_DATABASE_URL").then(|| database_url.to_owned());
    let worker_ports = wiring::ports(&lookup)
        .map_err(setup("the worker ports"))?
        .ok_or_else(|| SliceError::Setup("no database is configured".into()))?;
    let mut db = DbSettings::from_lookup(&lookup).map_err(setup("the database settings"))?;
    db.pool_max = POOL_MAX;
    let endpoints = GithubEndpoints {
        api_url: info.api_url.clone(),
        git_url: info.git_url.clone(),
    };
    let parts = Parts {
        pool: pool::connect_lazy(&db).map_err(setup("the pool"))?,
        settings: worktree_settings(dirs),
        github: github_client(endpoints.clone(), app_key_pem)?,
        endpoints,
        redactor: Redactor {
            registry: Arc::new(SecretRegistry::new()),
        },
    };
    let store = PvcStore::open(dirs.artifacts.clone())
        .await
        .map_err(setup("the artifact store"))?;
    let settings = DeliverySettings {
        tool_poll: Duration::from_millis(100),
        ..DeliverySettings::default()
    };
    let steps = DeliverySteps::new(
        parts.delivery(dirs, Arc::new(store))?,
        settings,
        parts.redactor.clone(),
        Arc::new(SystemClock),
    );
    let mut executor: Arc<dyn StepExecutor> = Arc::new(DeliveryExecutor {
        handler: Arc::new(steps),
    });
    if deploy {
        let approvals = Arc::new(PgReleaseApproval::new(
            parts.pool.clone(),
            Arc::new(SystemClock),
        ));
        let release = Release {
            deploy: Arc::new(DeployExecutor {
                dispatcher: Arc::new(FakeDispatcher::default()),
                operations: approvals.clone(),
                poll: Duration::from_millis(500),
                wait: Duration::from_millis(DEPLOY_WAIT_MS),
            }),
            operations: approvals,
        };
        executor = release.wrap(executor);
    }
    let records = PgPullRequests::new(parts.pool.clone(), Arc::new(SystemClock));
    let reconciler = PullRequestReconciler::new(
        Arc::new(records),
        parts.github.clone(),
        Arc::new(SystemClock),
        RECONCILE_EVERY,
    );
    let tool_settings = ToolWorkerSettings {
        idle: Duration::from_millis(100),
        maintenance_every: Duration::from_secs(60),
        batch: 50,
    };
    let tool_worker = ToolWorker::new(parts.executor(), reconciler, tool_settings);
    let worker_settings =
        WorkerSettings::from_lookup(&|_| None, 100).map_err(setup("the worker settings"))?;

    // The tool worker stops after the dispatch slots, which may wait for one of its calls.
    let (stop, stopped) = watch::channel(false);
    let dispatch = async {
        let outcome = worker::run(worker_ports, executor, worker_settings, shutdown).await;
        stop.send_replace(true);
        outcome
    };
    let both = async { tokio::join!(dispatch, tool_worker.run(stopped.clone())) };
    tokio::pin!(both);
    let mut ending = stopped.clone();
    let outcome = tokio::select! {
        (outcome, ()) = &mut both => outcome,
        _ = ending.changed() => {
            tokio::time::timeout(STOP_DEADLINE, both)
                .await
                .map_err(|_| SliceError::Timeout("the stop of the tool worker".into()))?
                .0
        }
    };
    outcome.map_err(setup("the worker"))
}
