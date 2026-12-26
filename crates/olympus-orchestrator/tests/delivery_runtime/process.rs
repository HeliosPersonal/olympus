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

pub struct Fixture {
    pub db: TestDb,
    pub github: FakeGithub,
    pub cluster: FakeCluster,
    pub dirs: TempDir,
    pub token_file: PathBuf,
}

impl Fixture {
    pub async fn start() -> Self {
        let db = TestDb::fresh().await;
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
        }
    }

    pub fn orchestrator(&self, binary: &std::path::Path) -> Command {
        let mut command = Command::new(binary);
        command
            .env_clear()
            .env("PATH", std::env::var_os("PATH").expect("PATH for git"))
            .env("OLYMPUS_ENV", "development")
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
        let binary =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/olympus-admin");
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
        ]);
        self.admin(&[
            "register-provider-account",
            "--slug",
            "constant-learning",
            "--name",
            "fixture",
            "--secret-ref",
            "olympus-fixture-account",
        ]);
        self.admin(&[
            "protect-path",
            "--project-id",
            &project,
            "--pattern",
            "/tools/deployment/**",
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
                file.to_str().unwrap(),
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
