//! The part of the fixture that no restart touches: the fake GitHub, the completer that ends
//! every CI run 5 s after its dispatch, and what an operator sets up before the first run.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use chrono::TimeDelta;
use olympus_app::{
    agent_jobs::ports::{JobAdmin, NewGrant},
    capacity::CapacityControl,
    delivery::ports::DeliveryAdmin,
    profiles::RoleProfiles,
    tools::ToolLedger,
    usage::{NewProviderAccount, ProviderAdmin},
    worktrees::mirror::{MirrorSourceRevision, RepositoryMirror, SourceRevisionResolver},
};
use olympus_domain::{
    agent_contract::{ClientKind, Effort, ToolName},
    clock::Clock,
    domain::actor::Actor,
    ids::ProjectId,
    profiles::{FailoverPolicy, NewProfile, ProfileBudget},
    workflow::roles::Role,
};
use olympus_integrations::{mirror::GitMirror, settings::WorktreeSettings};
use olympus_platform::clock::SystemClock;
use olympus_postgres::{
    PgCapacity, agent_jobs::PgJobAdmin, delivery::PgDeliveryAdmin, profiles::PgRoleProfiles,
    tools::PgToolLedger, usage::PgProviderAccounts, workflow::role_branch::PgRoleBranches,
};
use olympus_testkit::github::{FakeGithub, app_keys};
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio::task::JoinHandle;

use super::{
    CI_WORKFLOW, Dirs, GITHUB_FILE, PROJECT_SLUG, REPOSITORY, SliceError, WorldInfo,
    cluster::MODEL, fixtures_dir, setup,
};

const REPO_FILES: [&str; 3] = ["AGENTS.md", "src/greeter.txt", "tests/acceptance/.gitkeep"];
const ROLES: [Role; 5] = [
    Role::Explorer,
    Role::Analyst,
    Role::Developer,
    Role::Qa,
    Role::Oracle,
];
/// A push is refused for a project that protects no path.
const PROTECTED_PATHS: [&str; 1] = ["/tools/deployment/**"];
const CI_DURATION: Duration = Duration::from_secs(5);
const CI_POLL: Duration = Duration::from_millis(200);

pub(super) fn worktree_settings(dirs: &Dirs) -> WorktreeSettings {
    WorktreeSettings {
        repo_cache: dirs.work.join("cache"),
        worktree_root: dirs.work.join("worktrees"),
        bundle_max_bytes: 209_715_200,
    }
}

pub struct World {
    github: Arc<FakeGithub>,
    info: WorldInfo,
    completer: JoinHandle<()>,
}

impl Drop for World {
    fn drop(&mut self) {
        self.completer.abort();
    }
}

/// Replaces `github.json` in one step, so that a reader never sees half of it.
fn keep(github: &FakeGithub, work: &Path) -> std::io::Result<()> {
    let calls: Vec<Value> = github
        .calls()
        .iter()
        .map(|call| {
            json!({
                "endpoint": format!("{:?}", call.endpoint),
                "repository": call.repository,
                "status": call.status,
            })
        })
        .collect();
    let dispatches: Vec<Value> = github
        .dispatches()
        .iter()
        .map(|dispatch| {
            json!({
                "workflow": dispatch.workflow,
                "git_ref": dispatch.git_ref,
                "run_id": dispatch.run_id,
                "head_sha": dispatch.head_sha,
            })
        })
        .collect();
    let state = json!({
        "calls": calls,
        "pull_requests": github.pull_requests(REPOSITORY),
        "dispatches": dispatches,
    });
    let next = work.join("github.json.next");
    std::fs::write(&next, state.to_string())?;
    std::fs::rename(next, work.join(GITHUB_FILE))
}

async fn complete_ci(github: Arc<FakeGithub>, dirs: Dirs) {
    let mut seen = BTreeMap::new();
    let mut done = BTreeSet::new();
    loop {
        for dispatch in github.dispatches() {
            let first = *seen.entry(dispatch.run_id).or_insert_with(Instant::now);
            if first.elapsed() >= CI_DURATION && done.insert(dispatch.run_id) {
                let checks = [("completed", Some("success"))];
                github.set_check_runs(REPOSITORY, &dispatch.head_sha, &checks);
                github.complete_run(REPOSITORY, dispatch.run_id, "success");
            }
        }
        if let Err(error) = keep(&github, &dirs.work) {
            tracing::error!(%error, "cannot keep the state of the fake GitHub");
        }
        tokio::time::sleep(CI_POLL).await;
    }
}

/// The protected paths, the repository, the workflow, the profiles with their allowlists, the
/// account and the grant.
async fn set_up(app: &PgPool, project: ProjectId) -> Result<(), SliceError> {
    let actor = Actor::System;
    let clock = Arc::new(SystemClock);
    let account = NewProviderAccount {
        name: "main".into(),
        secret_ref: "olympus-provider-main".into(),
        monthly_fee_usd_micros: None,
    };
    let tools = PgToolLedger::new(app.clone(), clock.clone());
    for pattern in PROTECTED_PATHS {
        tools
            .protect_path(&actor, project, pattern)
            .await
            .map_err(setup("a protected path"))?;
    }
    PgProviderAccounts::new(app.clone(), clock.clone())
        .register(&actor, PROJECT_SLUG, account)
        .await
        .map_err(setup("the provider account"))?;
    let delivery = PgDeliveryAdmin::new(app.clone(), clock.clone());
    delivery
        .publish_agent_workflow(&actor, PROJECT_SLUG)
        .await
        .map_err(setup("the workflow"))?;
    delivery
        .set_repository(&actor, PROJECT_SLUG, REPOSITORY, CI_WORKFLOW)
        .await
        .map_err(setup("the repository"))?;
    let profiles = PgRoleProfiles::new(app.clone(), clock.clone());
    let jobs = PgJobAdmin::new(app.clone(), clock);
    for role in ROLES {
        let mut tools = vec![ToolName::Read, ToolName::Search];
        if matches!(role, Role::Developer | Role::Qa) {
            tools.extend([ToolName::Edit, ToolName::Test]);
        }
        let profile = NewProfile {
            project_id: project,
            role,
            profile_key: role.as_str().to_owned(),
            client: ClientKind::ClaudeCode,
            model: MODEL.to_owned(),
            effort: Some(Effort::Medium),
            instructions: format!("Do the work of the {}.", role.as_str()),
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
            .publish(&actor, profile)
            .await
            .map_err(setup("a profile"))?;
        jobs.publish_allowlist(&actor, project, role, vec!["api.anthropic.com".to_owned()])
            .await
            .map_err(setup("an allowlist"))?;
    }
    let grant = NewGrant {
        project_id: project,
        namespace: "olympus-agents".to_owned(),
        roles: ROLES.to_vec(),
        expires_at: SystemClock.now() + TimeDelta::days(30),
    };
    jobs.issue_grant(&actor, grant)
        .await
        .map_err(setup("the execution grant"))?;
    Ok(())
}

/// The key of the fake GitHub App, readable by the owner of the file only.
fn write_key(path: &Path) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    options
        .open(path)?
        .write_all(app_keys()[0].private_pem.as_bytes())
}

impl World {
    /// The project `constant-learning` and its task `T-1` must exist.
    pub async fn start(app: PgPool, admin: PgPool, dirs: Dirs) -> Result<World, SliceError> {
        let clock = Arc::new(SystemClock);
        let project: uuid::Uuid =
            sqlx::query_scalar("SELECT id FROM olympus.project WHERE slug = $1")
                .bind(PROJECT_SLUG)
                .fetch_optional(&admin)
                .await
                .map_err(setup("the project"))?
                .ok_or_else(|| SliceError::Setup(format!("no project {PROJECT_SLUG}")))?;
        let project = ProjectId(project);
        PgCapacity::new(app.clone(), clock.clone())
            .set_max_active(&Actor::System, 1000)
            .await
            .map_err(setup("the capacity"))?;

        let settings = worktree_settings(&dirs);
        for dir in [
            &settings.repo_cache,
            &settings.worktree_root,
            &dirs.work.join("scratch"),
        ] {
            std::fs::create_dir_all(dir).map_err(setup("the work directory"))?;
        }
        let repo = fixtures_dir().join("repo");
        let mut files = Vec::new();
        for path in REPO_FILES {
            let content = std::fs::read_to_string(repo.join(path)).map_err(setup(path))?;
            files.push((path, content));
        }
        let files: Vec<(&str, &str)> = files
            .iter()
            .map(|(path, content)| (*path, content.as_str()))
            .collect();
        let github = Arc::new(FakeGithub::start(clock.clone(), &[REPOSITORY], &files).await);
        let remote = github.repo_dir(REPOSITORY);
        GitMirror::new(&settings)
            .fetch(PROJECT_SLUG, &remote.to_string_lossy())
            .await
            .map_err(setup("the mirror"))?;
        let resolver = MirrorSourceRevision::new(
            Arc::new(PgRoleBranches::new(app.clone(), clock)),
            Arc::new(GitMirror::new(&settings)),
        );
        let source_revision = resolver
            .resolve(project)
            .await
            .map_err(setup("the source revision"))?
            .ok_or_else(|| SliceError::Setup("the mirror has no head".into()))?;

        set_up(&app, project).await?;
        let info = WorldInfo {
            project_id: project,
            api_url: github.api_url(),
            git_url: github.git_url(),
            source_revision,
        };
        std::fs::write(dirs.work.join("world.json"), info.to_json().to_string())
            .map_err(setup("world.json"))?;
        write_key(&dirs.work.join("github-app.pem")).map_err(setup("the app key"))?;
        keep(&github, &dirs.work).map_err(setup(GITHUB_FILE))?;
        let completer = tokio::spawn(complete_ci(github.clone(), dirs));
        Ok(World {
            github,
            info,
            completer,
        })
    }

    pub fn info(&self) -> &WorldInfo {
        &self.info
    }

    pub fn github(&self) -> &FakeGithub {
        &self.github
    }
}
