//! Composition of delivery ports for the orchestrator process.
use std::{path::PathBuf, sync::Arc};

use olympus_app::{
    agent_jobs::{JobReaper, JobRunner, checks::JobCheckRunner},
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
use olympus_blobstore::PvcStore;
use olympus_domain::{
    agent_token::AgentTokenKey, domain::actor::Actor, redact::Redactor, workflow::scope::ScopeRules,
};
use olympus_integrations::{
    delivery_sources::GitRunSources,
    github::{GitCliRemote, GithubEndpoints, HttpGithub, TokenMinter},
    kubernetes::{AgentJobSettings, ClusterConnection, KubeJobCluster},
    mirror::{GitMirror, GithubMirror},
    settings::WorktreeSettings,
    worktrees::GitWorktrees,
};
use olympus_orchestrator::{
    delivery::DeliveryExecutor, dispatch::StepExecutor, release::ReleaseConfigError as Error,
};
use olympus_platform::clock::SystemClock;
use olympus_postgres::{
    PgArtifactCatalog,
    agent::PgAttemptRecords,
    agent_jobs::PgJobLedger,
    delivery::PgDeliveryLedger,
    evidence::PgVerificationLedger,
    mirror::PgMirrorProjects,
    profiles::PgRoleProfiles,
    release::PgReleaseEvidence,
    storage::{pool, settings::DbSettings},
    tools::{PgPullRequests, PgToolLedger},
    usage::PgUsageLedger,
    workflow::{
        attempt_pin::PgAttemptInputs, context_pack::PgBriefLedger, role_branch::PgRoleBranches,
    },
};

use crate::mirror_refresh::MirrorRefresh;

fn missing(name: &'static str) -> Error {
    Error::Missing(name)
}
fn integration_error(error: olympus_integrations::settings::SettingsError) -> Error {
    match error {
        olympus_integrations::settings::SettingsError::Missing(name) => Error::Missing(name),
        olympus_integrations::settings::SettingsError::Invalid(name) => Error::Invalid(name),
    }
}
fn database_error(error: olympus_postgres::storage::settings::SettingsError) -> Error {
    use olympus_postgres::storage::settings::SettingsError;
    match error {
        SettingsError::MissingUrl => Error::Missing("OLYMPUS_DATABASE_URL"),
        SettingsError::InvalidUrl => Error::Invalid("OLYMPUS_DATABASE_URL"),
        SettingsError::PoolMaxOutOfRange(_) => Error::Invalid("OLYMPUS_DB_POOL_MAX"),
        SettingsError::PoolMinAboveMax { .. } => Error::Invalid("OLYMPUS_DB_POOL_MIN"),
        SettingsError::AcquireTimeoutOutOfRange(_) => {
            Error::Invalid("OLYMPUS_DB_ACQUIRE_TIMEOUT_MS")
        }
        SettingsError::Invalid { var, .. } => Error::Invalid(var),
    }
}

pub struct DeliveryRuntime {
    pub executor: Arc<dyn StepExecutor>,
    pub ledger: Arc<dyn olympus_app::delivery::ports::AgentLedger>,
    pub tools: ToolWorker,
    pub reaper: JobReaper,
}

/// Reap existing Jobs even when delivery and its GitHub configuration are absent.
#[cfg(not(feature = "delivery-fixture-dispatch"))]
pub fn standalone_reaper(get: &dyn Fn(&str) -> Option<String>) -> Result<Option<JobReaper>, Error> {
    if get("OLYMPUS_DATABASE_URL").is_none_or(|value| value.is_empty())
        || !std::path::Path::new("/var/run/secrets/kubernetes.io/serviceaccount/ca.crt").is_file()
    {
        return Ok(None);
    }
    let db = DbSettings::from_lookup(get).map_err(database_error)?;
    let pool = pool::connect_lazy(&db).map_err(|_| Error::Invalid("OLYMPUS_DATABASE_URL"))?;
    let namespace = get("OLYMPUS_AGENT_NAMESPACE").unwrap_or_else(|| {
        olympus_platform::runtime_settings::default_value(
            olympus_platform::runtime_settings::Binary::Orchestrator,
            "OLYMPUS_AGENT_NAMESPACE",
        )
        .expect("catalogued namespace default")
        .to_owned()
    });
    let cluster = KubeJobCluster::for_reaping(ClusterConnection::in_cluster(), namespace).map_err(
        |error| match error {
            olympus_integrations::kubernetes::ClusterSetupError::InvalidNamespace => {
                Error::Invalid("OLYMPUS_AGENT_NAMESPACE")
            }
            _ => Error::Invalid("/var/run/secrets/kubernetes.io/serviceaccount/ca.crt"),
        },
    )?;
    let clock = Arc::new(SystemClock);
    let ledger = Arc::new(PgJobLedger::new(pool, clock.clone()).credential_closed());
    Ok(Some(JobReaper::new(
        ledger,
        Arc::new(cluster),
        clock,
        Actor::Orchestrator("job-reaper".into()),
    )))
}

/// The ports of the mirror refresh, or `None` when no repository is configured.
pub fn mirror_refresh(
    get: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<MirrorRefresh>, Error> {
    if get("OLYMPUS_GITHUB_REPOSITORIES").is_none() {
        return Ok(None);
    }
    let settings = WorktreeSettings::from_lookup(get).map_err(integration_error)?;
    let db = DbSettings::from_lookup(get).map_err(database_error)?;
    let pool = pool::connect_lazy(&db).map_err(|_| Error::Invalid("OLYMPUS_DATABASE_URL"))?;
    let minter = TokenMinter::from_lookup(get, Arc::new(SystemClock)).map_err(integration_error)?;
    #[cfg(feature = "delivery-fixture-dispatch")]
    let endpoints = GithubEndpoints::fixture_from_lookup(get).map_err(integration_error)?;
    #[cfg(not(feature = "delivery-fixture-dispatch"))]
    let endpoints = GithubEndpoints::from_lookup(get).map_err(integration_error)?;
    let github = HttpGithub::new(endpoints.clone(), minter)
        .map_err(|_| Error::Invalid("OLYMPUS_GITHUB_API_URL"))?;
    Ok(Some(MirrorRefresh {
        projects: Arc::new(PgMirrorProjects::new(pool)),
        github: Arc::new(github),
        mirror: Arc::new(GithubMirror::new(GitMirror::new(&settings), endpoints)),
    }))
}

pub async fn build(get: &dyn Fn(&str) -> Option<String>) -> Result<DeliveryRuntime, Error> {
    #[cfg(feature = "delivery-fixture-dispatch")]
    if get("OLYMPUS_ENV").as_deref() != Some("development") {
        return Err(Error::Invalid("OLYMPUS_ENV"));
    }
    let settings = WorktreeSettings::from_lookup(get).map_err(integration_error)?;
    let scratch = PathBuf::from(
        get("OLYMPUS_DELIVERY_SCRATCH_ROOT")
            .ok_or_else(|| missing("OLYMPUS_DELIVERY_SCRATCH_ROOT"))?,
    );
    if !scratch.is_absolute()
        || scratch
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        || scratch.starts_with(&settings.repo_cache)
        || scratch.starts_with(&settings.worktree_root)
        || settings.repo_cache.starts_with(&scratch)
        || settings.worktree_root.starts_with(&scratch)
    {
        return Err(Error::Invalid("OLYMPUS_DELIVERY_SCRATCH_ROOT"));
    }
    let pool = pool::connect_lazy(&DbSettings::from_lookup(get).map_err(database_error)?)
        .map_err(|_| Error::Invalid("OLYMPUS_DATABASE_URL"))?;
    let clock = Arc::new(SystemClock);
    let actor = Actor::Orchestrator("delivery".into());
    #[cfg(feature = "delivery-fixture-dispatch")]
    let endpoints = GithubEndpoints::fixture_from_lookup(get).map_err(integration_error)?;
    #[cfg(not(feature = "delivery-fixture-dispatch"))]
    let endpoints = GithubEndpoints::from_lookup(get).map_err(integration_error)?;
    let github = Arc::new(
        HttpGithub::new(
            endpoints.clone(),
            TokenMinter::from_lookup(get, clock.clone()).map_err(integration_error)?,
        )
        .map_err(|_| Error::Invalid("OLYMPUS_GITHUB_API_URL"))?,
    );
    let roles: Arc<dyn RoleBranches> = Arc::new(PgRoleBranches::new(pool.clone(), clock.clone()));
    let git: Arc<dyn WorktreeRepository> = Arc::new(GitWorktrees::new(&settings));
    let worktrees = Arc::new(RoleWorktrees::new(roles.clone(), git.clone()));
    let redactor = Redactor::default();
    let tools = Arc::new(ToolExecutor::new(
        ToolPorts {
            ledger: Arc::new(PgToolLedger::new(pool.clone(), clock.clone())),
            github: github.clone(),
            remote: Arc::new(GitCliRemote::new(endpoints.clone())),
            roles: roles.clone(),
            git: git.clone(),
        },
        redactor.clone(),
        actor.clone(),
    ));
    let agents = Arc::new(PgDeliveryLedger::new(pool.clone(), clock.clone()));
    let sources = Arc::new(GitRunSources::new(settings.repo_cache.clone(), scratch));
    let catalog = Arc::new(PgArtifactCatalog::new(pool.clone()));
    let root = get("OLYMPUS_ARTIFACT_ROOT").ok_or_else(|| missing("OLYMPUS_ARTIFACT_ROOT"))?;
    let store = Arc::new(
        PvcStore::open(PathBuf::from(root))
            .await
            .map_err(|_| Error::Invalid("OLYMPUS_ARTIFACT_ROOT"))?,
    );
    #[cfg(feature = "delivery-fixture-dispatch")]
    let job_ledger = Arc::new(PgJobLedger::new(pool.clone(), clock.clone()).fixture_only());
    #[cfg(not(feature = "delivery-fixture-dispatch"))]
    let job_ledger = Arc::new(PgJobLedger::new(pool.clone(), clock.clone()).credential_closed());
    let token = get("OLYMPUS_AGENT_TOKEN_KEY").ok_or_else(|| missing("OLYMPUS_AGENT_TOKEN_KEY"))?;
    let key = AgentTokenKey::from_base64(&token)
        .map_err(|_| Error::Invalid("OLYMPUS_AGENT_TOKEN_KEY"))?;
    #[cfg(feature = "delivery-fixture-dispatch")]
    let connection = ClusterConnection {
        base_url: get("OLYMPUS_FIXTURE_KUBE_URL")
            .ok_or_else(|| missing("OLYMPUS_FIXTURE_KUBE_URL"))?,
        token_file: PathBuf::from(
            get("OLYMPUS_FIXTURE_KUBE_TOKEN_FILE")
                .ok_or_else(|| missing("OLYMPUS_FIXTURE_KUBE_TOKEN_FILE"))?,
        ),
        ca_file: None,
    };
    #[cfg(feature = "delivery-fixture-dispatch")]
    let cluster = Arc::new(
        KubeJobCluster::fixture(
            connection,
            AgentJobSettings::from_lookup(get).map_err(integration_error)?,
        )
        .map_err(|error| match error {
            olympus_integrations::kubernetes::ClusterSetupError::InvalidFixture(name) => {
                Error::Invalid(name)
            }
            _ => Error::Invalid("OLYMPUS_FIXTURE_KUBE_URL"),
        })?,
    );
    #[cfg(not(feature = "delivery-fixture-dispatch"))]
    let cluster = Arc::new(
        KubeJobCluster::new(
            ClusterConnection::in_cluster(),
            AgentJobSettings::from_lookup(get).map_err(integration_error)?,
        )
        .map_err(|_| Error::Invalid("/var/run/secrets/kubernetes.io/serviceaccount/ca.crt"))?,
    );
    let reaper = JobReaper::new(
        job_ledger.clone(),
        cluster.clone(),
        clock.clone(),
        actor.clone(),
    )
    .with_worktrees(worktrees.clone(), git.clone());
    let jobs = Arc::new(JobRunner::new(
        job_ledger.clone(),
        cluster,
        clock.clone(),
        key,
        actor.clone(),
    ));
    let runner = Arc::new(JobCheckRunner::new(
        jobs.clone(),
        sources.clone(),
        agents.clone(),
        catalog.clone(),
        store.clone(),
        clock.clone(),
        actor.clone(),
    ));
    let worker_executor = ToolExecutor::new(
        ToolPorts {
            ledger: Arc::new(PgToolLedger::new(pool.clone(), clock.clone())),
            github: github.clone(),
            remote: Arc::new(GitCliRemote::new(endpoints)),
            roles: roles.clone(),
            git: git.clone(),
        },
        redactor.clone(),
        actor,
    );
    let reconciler = PullRequestReconciler::new(
        Arc::new(PgPullRequests::new(pool.clone(), clock.clone())),
        github.clone(),
        clock.clone(),
        RECONCILE_EVERY,
    );
    let tool_worker = ToolWorker::new(worker_executor, reconciler, ToolWorkerSettings::default());
    let verification = Arc::new(VerificationService::new(
        VerificationPorts {
            ledger: Arc::new(PgVerificationLedger::new(pool.clone(), clock.clone())),
            roles,
            worktrees: worktrees.clone(),
            git,
            composition: Arc::new(GitWorktrees::new(&settings)),
            catalog: catalog.clone(),
            store: store.clone(),
            runner,
            tools: Arc::new(PgToolLedger::new(pool.clone(), clock.clone())),
        },
        ScopeRules::default_acceptance(),
        redactor.clone(),
        clock.clone(),
    ));
    let ports = DeliveryPorts {
        gates: agents.clone(),
        ci: agents.clone(),
        tools,
        tool_ledger: Arc::new(PgToolLedger::new(pool.clone(), clock.clone())),
        github: github.clone(),
        agents: agents.clone(),
        sources,
        roles: worktrees,
        verification,
        inputs: Arc::new(PgAttemptInputs::new(pool.clone(), clock.clone())),
        briefs: Arc::new(PgBriefLedger::new(pool.clone(), clock.clone())),
        profiles: Arc::new(PgRoleProfiles::new(pool.clone(), clock.clone())),
        usage: Arc::new(PgUsageLedger::new(pool.clone(), clock.clone())),
        records: Arc::new(PgAttemptRecords::new(pool.clone(), clock.clone())),
        jobs,
        job_ledger,
        catalog,
        store,
        candidate: CandidatePorts {
            ledger: agents.clone(),
            github,
            evidence: Arc::new(PgReleaseEvidence::new(pool, clock.clone())),
        },
    };
    Ok(DeliveryRuntime {
        ledger: agents,
        executor: Arc::new(DeliveryExecutor {
            handler: Arc::new(DeliverySteps::new(
                ports,
                DeliverySettings::default(),
                redactor,
                clock,
            )),
        }),
        tools: tool_worker,
        reaper,
    })
}
