//! Test harness shared by the crates that need a disposable PostgreSQL or a controllable clock.
//!
//! A dev-dependency only. Production dependencies never include it.

use std::sync::{Mutex, MutexGuard, PoisonError};

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use olympus_domain::clock::Clock;

pub mod artifact_contract;
pub mod artifact_service;
pub mod azurite;
pub mod binaries;
pub mod executable;
pub mod fake_cluster;
pub mod git;
pub mod github;
pub mod owner_channel;
pub mod release;
pub mod telegram;

pub use olympus_blobstore::PvcStore;

mod ids {
    pub use super::new_id;
    pub use olympus_domain::ids::*;
}

pub fn new_id() -> Uuid {
    Uuid::now_v7()
}

/// Environment variable that points integration tests at a disposable PostgreSQL.
pub const DATABASE_URL_ENV: &str = "OLYMPUS_TEST_DATABASE_URL";

const LOCAL_HOSTS: [&str; 5] = ["127.0.0.1", "localhost", "[::1]", "::1", "postgres"];

#[derive(thiserror::Error, Debug, PartialEq)]
pub enum HarnessError {
    #[error(
        "OLYMPUS_TEST_DATABASE_URL is not set. Integration tests need a disposable PostgreSQL: run 'docker compose up -d postgres' and export OLYMPUS_TEST_DATABASE_URL=postgres://postgres:postgres@127.0.0.1:55432/postgres."
    )]
    Missing,
    #[error(
        "OLYMPUS_TEST_DATABASE_URL is not set. Integration tests need a disposable PostgreSQL: run 'docker compose up -d postgres' and export OLYMPUS_TEST_DATABASE_URL=postgres://postgres:postgres@127.0.0.1:55432/postgres."
    )]
    Empty,
    #[error(
        "OLYMPUS_TEST_DATABASE_URL must point to a disposable local PostgreSQL (host 127.0.0.1, localhost or postgres); refusing '{host}'"
    )]
    NonLocal { host: String },
    #[error("OLYMPUS_TEST_DATABASE_URL is not a valid PostgreSQL URL: {0}")]
    Unparsable(String),
}

/// Validates the raw value of `OLYMPUS_TEST_DATABASE_URL` and returns it unchanged.
///
/// Pure, so it can be unit-tested without touching the environment. Refuses any host that is
/// not local, so a test never creates roles or databases on a shared server.
pub fn database_url_from(value: Option<&str>) -> Result<String, HarnessError> {
    let url = match value {
        None => return Err(HarnessError::Missing),
        Some(raw) if raw.trim().is_empty() => return Err(HarnessError::Empty),
        Some(raw) => raw,
    };
    let parsed = url::Url::parse(url).map_err(|e| HarnessError::Unparsable(e.to_string()))?;
    if !matches!(parsed.scheme(), "postgres" | "postgresql") {
        return Err(HarnessError::Unparsable(format!(
            "unsupported scheme '{}'",
            parsed.scheme()
        )));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| HarnessError::Unparsable("the URL has no host".to_owned()))?;
    if !LOCAL_HOSTS.contains(&host) {
        return Err(HarnessError::NonLocal {
            host: host.to_owned(),
        });
    }
    Ok(url.to_owned())
}

/// Reads `OLYMPUS_TEST_DATABASE_URL` and panics with an actionable message when it is unset,
/// empty, unparsable or non-local. Integration tests call this and never skip.
// reason: test harness boundary
#[allow(clippy::disallowed_methods)]
pub fn require_database_url() -> String {
    let value = std::env::var(DATABASE_URL_ENV).ok();
    match database_url_from(value.as_deref()) {
        Ok(url) => url,
        Err(err) => panic!("{err}"),
    }
}

/// A clock that only moves when the test tells it to.
#[derive(Debug)]
pub struct ManualClock {
    now: Mutex<DateTime<Utc>>,
}

impl ManualClock {
    pub fn new(start: DateTime<Utc>) -> Self {
        Self {
            now: Mutex::new(start),
        }
    }

    /// Replaces the current time.
    pub fn set(&self, at: DateTime<Utc>) {
        *self.locked() = at;
    }

    /// Moves the current time forward by `by`.
    pub fn advance(&self, by: Duration) {
        *self.locked() += by;
    }

    fn locked(&self) -> MutexGuard<'_, DateTime<Utc>> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Clock for ManualClock {
    fn now(&self) -> DateTime<Utc> {
        *self.locked()
    }
}

pub const TEST_MIGRATOR_PASSWORD: &str = "olympus_test_migrator";
pub const TEST_APP_PASSWORD: &str = "olympus_test_app";
pub const TEST_BACKUP_PASSWORD: &str = "olympus_test_backup";

pub struct TestDb {
    pub name: String,
    pub admin: sqlx::PgPool,
    pub migrator: sqlx::PgPool,
    pub app: sqlx::PgPool,
}

impl TestDb {
    pub async fn fresh() -> Self {
        Self::create(None).await
    }
    pub async fn upgraded_from(version: i64) -> Self {
        Self::create(Some(version)).await
    }
    // reason: test harness boundary
    #[allow(clippy::disallowed_methods)]
    async fn create(version: Option<i64>) -> Self {
        use olympus_postgres::storage::{migrate, roles};
        let base = require_database_url();
        let cluster = sqlx::PgPool::connect(&base)
            .await
            .expect("connect test cluster");
        let token = std::env::var("OLYMPUS_TEST_FIXTURE_TOKEN")
            .expect("OLYMPUS_TEST_FIXTURE_TOKEN is required for a disposable database fixture");
        assert!(
            token.len() >= 32 && token.chars().all(|c| c.is_ascii_hexdigit()),
            "invalid fixture token"
        );
        roles::ensure_fixture_roles(
            &cluster,
            &roles::RolePasswords {
                migrator: TEST_MIGRATOR_PASSWORD.into(),
                app: TEST_APP_PASSWORD.into(),
                backup: TEST_BACKUP_PASSWORD.into(),
            },
            &token,
        )
        .await
        .expect("create test roles");
        let name = format!("olympus_test_{}", uuid::Uuid::now_v7().simple());
        sqlx::query(&format!("CREATE DATABASE \"{name}\""))
            .execute(&cluster)
            .await
            .expect("create test database");
        let mut url = url::Url::parse(&base).expect("valid URL");
        url.set_path(&name);
        let admin = sqlx::PgPool::connect(url.as_str())
            .await
            .expect("connect test admin");
        roles::bootstrap_database(&admin, &name)
            .await
            .expect("bootstrap test database");
        url.set_username("olympus_migrator").expect("set user");
        url.set_password(Some(TEST_MIGRATOR_PASSWORD))
            .expect("set password");
        let migrator = sqlx::PgPool::connect(url.as_str())
            .await
            .expect("connect migrator");
        if let Some(version) = version {
            let all = migrate::migrator();
            let count = all.iter().take_while(|m| m.version <= version).count();
            let partial = sqlx::migrate::Migrator {
                migrations: std::borrow::Cow::Borrowed(&all.migrations[..count]),
                ignore_missing: false,
                locking: true,
                no_tx: false,
            };
            partial
                .run(&migrator)
                .await
                .expect("apply partial migrations");
        } else {
            migrate::run(&migrator).await.expect("apply migrations");
        }
        url.set_username("olympus_app").expect("set user");
        url.set_password(Some(TEST_APP_PASSWORD))
            .expect("set password");
        let app = sqlx::PgPool::connect(url.as_str())
            .await
            .expect("connect app");
        Self {
            name,
            admin,
            migrator,
            app,
        }
    }
    pub async fn apply_remaining(&self) {
        olympus_postgres::storage::migrate::run(&self.migrator)
            .await
            .expect("apply remaining migrations");
    }
    pub fn url_for(&self, user: &str, database: &str) -> String {
        let mut url = url::Url::parse(&require_database_url()).expect("valid URL");
        url.set_path(database);
        let password = match user {
            "olympus_migrator" => Some(TEST_MIGRATOR_PASSWORD),
            "olympus_app" => Some(TEST_APP_PASSWORD),
            "olympus_backup" => Some(TEST_BACKUP_PASSWORD),
            _ => None,
        };
        if let Some(password) = password {
            url.set_username(user).expect("set user");
            url.set_password(Some(password)).expect("set password");
        }
        url.into()
    }
}
impl Drop for TestDb {
    fn drop(&mut self) {
        let name = self.name.clone();
        let base = require_database_url();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("cleanup runtime");
            runtime.block_on(async move {
                let pool = sqlx::PgPool::connect(&base)
                    .await
                    .expect("connect for cleanup");
                sqlx::query(&format!("DROP DATABASE IF EXISTS \"{name}\" WITH (FORCE)"))
                    .execute(&pool)
                    .await
                    .expect("drop test database");
            });
        })
        .join()
        .expect("cleanup thread");
    }
}

/// Helpers for inserting test data as the fixture administrator.
pub mod fixtures {
    use super::TestDb;
    use crate::ids::{ProjectId, TaskId, new_id};

    #[derive(Debug, Clone)]
    pub struct TaskRow {
        pub id: TaskId,
        pub project_id: ProjectId,
        pub task_key: String,
        pub revision: i32,
        pub title: String,
    }

    pub async fn insert_project(db: &TestDb, slug: &str) -> ProjectId {
        let id = ProjectId(new_id());
        sqlx::query(
            "INSERT INTO olympus.project (id, slug, name, created_at) VALUES ($1, $2, $2, now())",
        )
        .bind(id.as_uuid())
        .bind(slug)
        .execute(&db.admin)
        .await
        .expect("insert project fixture");
        id
    }

    pub async fn insert_task(
        db: &TestDb,
        project: ProjectId,
        task_key: &str,
        title: &str,
    ) -> TaskRow {
        let id = TaskId(new_id());
        sqlx::query("INSERT INTO olympus.task (id, project_id, task_key, revision, title, created_at, updated_at) VALUES ($1, $2, $3, 1, $4, now(), now())")
            .bind(id.as_uuid()).bind(project.as_uuid()).bind(task_key).bind(title).execute(&db.admin).await.expect("insert task fixture");
        TaskRow {
            id,
            project_id: project,
            task_key: task_key.into(),
            revision: 1,
            title: title.into(),
        }
    }

    /// Creates a running run with `count` ready agent steps at the supplied clock instant.
    pub async fn insert_ready_steps(
        db: &TestDb,
        count: usize,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Vec<crate::ids::StepId> {
        use crate::ids::{RunId, StepId, WorkflowRevisionId};
        let project = insert_project(db, &format!("fixture-{}", new_id().simple())).await;
        let task = insert_task(db, project, "FIXTURE-1", "Fixture task").await;
        let workflow = WorkflowRevisionId(new_id());
        let run = RunId(new_id());
        sqlx::query("INSERT INTO olympus.workflow_revision (id,project_id,workflow_key,revision,schema_version,graph,graph_sha256,published_by,published_at) VALUES ($1,$2,'default',1,1,'{}',decode(repeat('00',32),'hex'),'fixture',$3)")
            .bind(workflow.as_uuid()).bind(project.as_uuid()).bind(now).execute(&db.admin).await.expect("insert workflow fixture");
        sqlx::query("INSERT INTO olympus.run (id,project_id,task_id,task_revision,task_snapshot,workflow_revision_id,source_revision,role_policy,budget,route,semantics_version,status,created_by,created_at,updated_at) VALUES ($1,$2,$3,1,'{}',$4,repeat('a',40),'{}','{}','{}',1,'running','fixture',$5,$5)")
            .bind(run.as_uuid()).bind(project.as_uuid()).bind(task.id.as_uuid()).bind(workflow.as_uuid()).bind(now).execute(&db.admin).await.expect("insert run fixture");
        let mut steps = Vec::with_capacity(count);
        for index in 0..count {
            let id = StepId(new_id());
            sqlx::query("INSERT INTO olympus.step (id,project_id,run_id,node_key,node_kind,status,available_at,created_at,updated_at) VALUES ($1,$2,$3,$4,'agent','ready',$5,$5,$5)")
                .bind(id.as_uuid()).bind(project.as_uuid()).bind(run.as_uuid()).bind(format!("n{index:02}")).bind(now).execute(&db.admin).await.expect("insert ready step fixture");
            steps.push(id);
        }
        steps
    }
}
