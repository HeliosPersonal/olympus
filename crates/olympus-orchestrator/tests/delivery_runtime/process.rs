//! External-process fixture. All credentials here are synthetic and all servers are loopback.

use std::{
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::Arc,
};

use olympus_platform::clock::SystemClock;
use olympus_testkit::{
    ManualClock, TestDb,
    fake_cluster::{FakeCluster, ORCHESTRATOR_TOKEN},
    github::{FakeGithub, app_keys},
};
use tempfile::TempDir;

pub const REPOSITORY: &str = "fixture-owner/constant-learning";
pub const TARGET: &str = "constant-learning-production";
pub const IMAGE_REPO: &str = "ghcr.io/fixture-owner/constant-learning";
pub const BUILD_WORKFLOW: &str =
    "fixture-owner/constant-learning/.github/workflows/candidate-build.yml@refs/heads/main";

/// The connection limits of the database roles count for the whole cluster, and every fixture
/// runs two product processes with several pools, so one fixture lives at a time.
static FIXTURES: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

pub struct Fixture {
    pub db: TestDb,
    pub github: FakeGithub,
    pub cluster: FakeCluster,
    pub dirs: TempDir,
    pub token_file: PathBuf,
    // Last, so that it is released after the database is gone.
    _permit: tokio::sync::SemaphorePermit<'static>,
}

impl Fixture {
    pub async fn start() -> Self {
        let permit = FIXTURES.acquire().await.expect("a fixture permit");
        let db = TestDb::fresh().await;
        // The schema accepts live provider references only. The fixture build requires
        // `olympus-fixture-` references, so only this disposable database accepts them.
        for statement in [
            "ALTER TABLE olympus.provider_account DROP CONSTRAINT provider_account_secret_ref_check",
            "ALTER TABLE olympus.provider_account ADD CONSTRAINT provider_account_secret_ref_check \
             CHECK (secret_ref ~ '^olympus-(provider|fixture)-[a-z0-9]([a-z0-9-]{0,38}[a-z0-9])?$')",
        ] {
            sqlx::query(statement)
                .execute(&db.admin)
                .await
                .expect("allow fixture Secret references");
        }
        let github = FakeGithub::start(
            Arc::new(SystemClock),
            &[REPOSITORY],
            &[("README.md", "synthetic fixture\n")],
        )
        .await;
        let cluster = FakeCluster::start(Arc::new(ManualClock::new(chrono::Utc::now()))).await;
        let dirs = tempfile::tempdir().expect("fixture directories");
        for name in ["artifacts", "mirrors", "worktrees", "scratch"] {
            std::fs::create_dir(dirs.path().join(name)).expect("create fixture directory");
        }
        let token_file = dirs.path().join("fixture-token");
        std::fs::write(&token_file, ORCHESTRATOR_TOKEN).expect("write synthetic token");
        Self {
            db,
            github,
            cluster,
            dirs,
            token_file,
            _permit: permit,
        }
    }

    pub fn orchestrator(&self, binary: &std::path::Path) -> Command {
        let mut command = Command::new(binary);
        command
            .env_clear()
            .env("PATH", std::env::var_os("PATH").expect("PATH for git"))
            .env("OLYMPUS_ENV", "development")
            // Each process stays far below the connection limit of its role.
            .env("OLYMPUS_DB_POOL_MAX", "3")
            .env(
                "OLYMPUS_DATABASE_URL",
                self.db.url_for("olympus_app", &self.db.name),
            )
            .env("OLYMPUS_ARTIFACT_ROOT", self.dirs.path().join("artifacts"))
            .env("OLYMPUS_REPO_CACHE", self.dirs.path().join("mirrors"))
            .env("OLYMPUS_WORKTREE_ROOT", self.dirs.path().join("worktrees"))
            .env(
                "OLYMPUS_DELIVERY_SCRATCH_ROOT",
                self.dirs.path().join("scratch"),
            )
            .env("OLYMPUS_GITHUB_APP_ID", "12345")
            .env("OLYMPUS_GITHUB_APP_INSTALLATION_ID", "678")
            .env("OLYMPUS_GITHUB_APP_PRIVATE_KEY", &app_keys()[0].private_pem)
            .env("OLYMPUS_GITHUB_REPOSITORIES", REPOSITORY)
            .env("OLYMPUS_GITHUB_API_URL", self.github.api_url())
            .env("OLYMPUS_GITHUB_GIT_URL", self.github.git_url())
            .env(
                "OLYMPUS_AGENT_TOKEN_KEY",
                "KioqKioqKioqKioqKioqKioqKioqKioqKioqKioqKio=",
            )
            .env(
                "OLYMPUS_AGENT_IMAGE",
                format!("fixture/agent@sha256:{}", "a".repeat(64)),
            )
            .env("OLYMPUS_AGENT_API_IP", "127.0.0.2")
            .env("OLYMPUS_AGENT_PROXY_IP", "127.0.0.3")
            .env("OLYMPUS_FIXTURE_KUBE_URL", self.cluster.base_url())
            .env("OLYMPUS_FIXTURE_KUBE_TOKEN_FILE", &self.token_file)
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }
}

/// The child cannot outlive the fixture on a panic.
pub struct Process(pub Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Fixture {
    /// Use the real admin process for all delivery configuration.
    pub fn admin(&self, args: &[&str]) -> serde_json::Value {
        let binary = olympus_testkit::binaries::api_binary("olympus-admin");
        let output = Command::new(binary)
            .args(args)
            .env(
                "OLYMPUS_DATABASE_URL",
                self.db.url_for("olympus_app", &self.db.name),
            )
            .env("OLYMPUS_DB_POOL_MAX", "2")
            .output()
            .expect("run olympus-admin (build the workspace first)");
        assert!(output.status.success(), "admin {args:?} failed: {output:?}");
        serde_json::from_slice(&output.stdout).expect("one admin JSON result")
    }

    pub fn configure_delivery(&self) -> String {
        self.configure_delivery_with_secret("olympus-fixture-account")
    }

    pub fn configure_delivery_with_secret(&self, secret_ref: &str) -> String {
        let project = self.admin(&[
            "register-project",
            "--slug",
            "constant-learning",
            "--name",
            "Constant Learning",
        ])["project_id"]
            .as_str()
            .expect("registered project id")
            .to_owned();
        self.admin(&["publish-agent-workflow", "--slug", "constant-learning"]);
        self.admin(&[
            "set-repository",
            "--slug",
            "constant-learning",
            "--repo",
            REPOSITORY,
            // The check Job of the paired verification runs in the image of the project.
            "--agent-image",
            &format!("fixture/agent@sha256:{}", "a".repeat(64)),
        ]);
        self.admin(&[
            "register-provider-account",
            "--slug",
            "constant-learning",
            "--name",
            "fixture",
            "--secret-ref",
            secret_ref,
        ]);
        self.admin(&[
            "protect-path",
            "--project-id",
            &project,
            "--pattern",
            "/tools/deployment/**",
        ]);
        self.admin(&[
            "set-automatic-merge",
            "--project-id",
            &project,
            "--enabled",
            "true",
        ]);
        // The merge step names the candidate build workflow of the one release target.
        let target = serde_json::json!({"target_id": TARGET, "namespace": "apps-production",
            "deployment": "constant-learning", "image_repo": IMAGE_REPO,
            "public_host": "constant-learning.example.org", "source_repository": REPOSITORY,
            "source_workflow": BUILD_WORKFLOW,
            "deploy_repository": "fixture-owner/infrastructure",
            "deploy_workflow": ".github/workflows/olympus-deploy.yml", "base_digest": null});
        let file = self.dirs.path().join("target.json");
        std::fs::write(&file, target.to_string()).expect("target fixture");
        self.admin(&[
            "register-release-target",
            "--slug",
            "constant-learning",
            "--file",
            file.to_str().expect("fixture path"),
        ]);
        let hosts = self.dirs.path().join("hosts.json");
        std::fs::write(&hosts, "[\"api.anthropic.com\"]").expect("hosts fixture");
        let hosts = hosts.to_str().expect("fixture path");
        for role in ["explorer", "analyst", "developer", "qa", "oracle"] {
            let tools = if role == "developer" || role == "qa" {
                vec!["read", "search", "edit", "test"]
            } else {
                vec!["read", "search"]
            };
            let profile = serde_json::json!({"project_id": project, "role": role, "profile_key": role,
                "client": "claude_code", "model": "claude-sonnet-4-5", "effort": "medium",
                "instructions": "Perform the fixture task.", "tools": tools,
                "budget": {"max_turns":40, "max_tokens":null, "max_wall_ms":600000, "max_run_tokens":null},
                "failover":{"allow_account_failover":false, "allow_runtime_failover":false}});
            let file = self.dirs.path().join(format!("{role}.json"));
            std::fs::write(&file, profile.to_string()).expect("profile fixture");
            self.admin(&[
                "publish-role-profile",
                "--project-id",
                &project,
                "--file",
                file.to_str().expect("fixture"),
            ]);
            self.admin(&[
                "publish-egress-allowlist",
                "--project-id",
                &project,
                "--role",
                role,
                "--hosts-file",
                hosts,
            ]);
        }
        self.admin(&[
            "issue-execution-grant",
            "--project-id",
            &project,
            "--namespace",
            "olympus-agents",
            "--roles",
            "explorer,analyst,developer,qa,oracle",
            "--expires-at",
            "2099-01-01T00:00:00Z",
        ]);
        project
    }
}

pub struct Api {
    pub address: std::net::SocketAddr,
    _process: Process,
}

impl Fixture {
    /// A synthetic owner session is bootstrap data; project and task changes use real processes.
    pub async fn start_api(&self) -> Api {
        let member = uuid::Uuid::now_v7();
        sqlx::query("INSERT INTO member (id, issuer, subject, display_name, role) VALUES ($1, 'https://issuer.example', $2, 'Fixture', 'owner'::member_role)")
            .bind(member).bind(member.to_string()).execute(&self.db.app).await.expect("insert fixture owner");
        sqlx::query("INSERT INTO session (id, token_hash, member_id, csrf_token, auth_time, expires_at) VALUES ($1, sha256($2::bytea), $3, 'csrf-fixture', now(), now() + interval '1 hour')")
            .bind(uuid::Uuid::now_v7()).bind(b"fixture-session".as_slice()).bind(member)
            .execute(&self.db.app).await.expect("insert fixture session");
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("reserve API port");
        let address = listener.local_addr().expect("fixture");
        drop(listener);
        let binary = olympus_testkit::binaries::api_binary("olympus-api");
        let child = Command::new(binary)
            .env_clear()
            .env("OLYMPUS_ENV", "development")
            // Each process stays far below the connection limit of its role.
            .env("OLYMPUS_DB_POOL_MAX", "3")
            .env(
                "OLYMPUS_DATABASE_URL",
                self.db.url_for("olympus_app", &self.db.name),
            )
            .env("OLYMPUS_API_BIND", address.to_string())
            .env("OLYMPUS_PUBLIC_ORIGIN", "https://olympus.example.com")
            // The fake Jobs call the API on its loopback address.
            .env(
                "OLYMPUS_ALLOWED_HOSTS",
                format!("olympus.example.com,127.0.0.1,{address}"),
            )
            .env("OLYMPUS_ARTIFACT_ROOT", self.dirs.path().join("artifacts"))
            .env("OLYMPUS_REPO_CACHE", self.dirs.path().join("mirrors"))
            .env("OLYMPUS_WORKTREE_ROOT", self.dirs.path().join("worktrees"))
            .env(
                "OLYMPUS_AGENT_TOKEN_KEY",
                "KioqKioqKioqKioqKioqKioqKioqKioqKioqKioqKio=",
            )
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("start API (build workspace first)");
        let mut api = Api {
            address,
            _process: Process(child),
        };
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if tokio::net::TcpStream::connect(address).await.is_ok() {
                break;
            }
            assert!(
                api._process.0.try_wait().expect("poll API").is_none(),
                "API exited before listening"
            );
            assert!(tokio::time::Instant::now() < deadline, "API did not listen");
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        api
    }
}

impl Api {
    pub async fn request(
        &self,
        method: &str,
        path: &str,
        body: &serde_json::Value,
    ) -> (u16, serde_json::Value) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let data = body.to_string();
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: olympus.example.com\r\nOrigin: https://olympus.example.com\r\nCookie: olympus_session=fixture-session\r\nX-CSRF-Token: csrf-fixture\r\nIdempotency-Key: t14-fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}",
            data.len()
        );
        let mut socket = tokio::net::TcpStream::connect(self.address)
            .await
            .expect("connect API");
        socket
            .write_all(request.as_bytes())
            .await
            .expect("send request");
        let mut response = Vec::new();
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            socket.read_to_end(&mut response),
        )
        .await
        .expect("API response deadline")
        .expect("read response");
        let response = String::from_utf8(response).expect("UTF-8 response");
        let (headers, body) = response.split_once("\r\n\r\n").expect("HTTP response");
        let status = headers
            .lines()
            .next()
            .expect("fixture")
            .split_whitespace()
            .nth(1)
            .expect("fixture")
            .parse()
            .expect("fixture");
        (
            status,
            serde_json::from_str(body).unwrap_or(serde_json::Value::Null),
        )
    }
}
