//! Real `olympus-orchestrator` processes of one scenario. Dropping a handle kills the process.

use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;

use super::Cluster;

pub struct Orchestrator {
    child: Child,
}

impl Drop for Orchestrator {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

impl Orchestrator {
    /// SIGKILL: the claims of this process stay until their lease expires.
    pub fn kill_hard(&mut self) {
        self.child.kill().expect("SIGKILL the orchestrator");
        self.child.wait().expect("reap the orchestrator");
    }

    /// SIGKILL at a moment at which this worker holds a claim. The process is stopped for the
    /// look, so its step cannot finish between the look and the kill.
    pub async fn kill_holding_a_claim(&mut self, cluster: &Cluster, worker_id: &str) {
        let pid = Pid::from_raw(self.child.id() as i32);
        let sql = format!(
            "SELECT count(*) FROM olympus.attempt WHERE worker_id='{worker_id}' AND status='started'"
        );
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            kill(pid, Signal::SIGSTOP).expect("SIGSTOP the orchestrator");
            // The server finishes what the process sent before it stopped.
            tokio::time::sleep(Duration::from_millis(100)).await;
            if cluster.count(&sql).await > 0 {
                break;
            }
            kill(pid, Signal::SIGCONT).expect("SIGCONT the orchestrator");
            assert!(Instant::now() < deadline, "{worker_id} holds no claim");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        self.kill_hard();
    }

    /// SIGTERM and wait for the exit.
    pub async fn terminate(&mut self) -> ExitStatus {
        let pid = Pid::from_raw(self.child.id() as i32);
        kill(pid, Signal::SIGTERM).expect("SIGTERM the orchestrator");
        self.wait_exit(Duration::from_secs(15)).await
    }

    pub async fn wait_exit(&mut self, within: Duration) -> ExitStatus {
        let deadline = Instant::now() + within;
        loop {
            if let Some(status) = self.child.try_wait().expect("try_wait the orchestrator") {
                return status;
            }
            assert!(
                Instant::now() < deadline,
                "olympus-orchestrator did not exit within {within:?}"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

/// The binary with the environment of the load profile. `OLYMPUS_ENV` is `development`.
pub fn command(cluster: &Cluster, worker_id: &str) -> Command {
    let profile = &cluster.profile;
    let number = |key: &str| profile.number(key).to_string();
    let mut command = Command::new(env!("CARGO_BIN_EXE_olympus-orchestrator"));
    command
        .env_remove("OLYMPUS_SEMANTICS_CURRENT")
        .env_remove("OLYMPUS_SEMANTICS_SUPPORTED")
        .env("OLYMPUS_ENV", "development")
        .env(
            "OLYMPUS_DATABASE_URL",
            cluster.db.url_for("olympus_app", &cluster.db.name),
        )
        .env("OLYMPUS_DB_POOL_MAX", number("worker_pool_max"))
        .env("OLYMPUS_ORCH_WORKER_ID", worker_id)
        .env("OLYMPUS_ORCH_SLOTS", number("slots"))
        .env("OLYMPUS_ORCH_TICK_MS", "100")
        .env("OLYMPUS_ORCH_EXECUTOR", "fixture")
        .env("OLYMPUS_FIXTURE_EXECUTOR_MS", number("executor_ms"))
        .env("OLYMPUS_CLAIM_LEASE_MS", number("lease_ms"))
        .env("OLYMPUS_CLAIM_HEARTBEAT_MS", number("heartbeat_ms"))
        .stdout(Stdio::null())
        .stderr(Stdio::inherit());
    command
}

async fn registered(cluster: &Cluster, mut command: Command, worker_id: &str) -> Orchestrator {
    let child = command.spawn().expect("spawn olympus-orchestrator");
    let orchestrator = Orchestrator { child };
    let sql = format!(
        "SELECT count(*) FROM olympus.orchestrator_instance WHERE worker_id='{worker_id}' AND stopped_at IS NULL"
    );
    cluster
        .wait_count(
            "the instance row of a started orchestrator",
            &sql,
            1,
            Duration::from_secs(10),
        )
        .await;
    orchestrator
}

/// Starts a worker on the release semantics and waits for its instance row.
pub async fn spawn(cluster: &Cluster, worker_id: &str) -> Orchestrator {
    registered(cluster, command(cluster, worker_id), worker_id).await
}

/// Starts a worker of a fixture build with other semantics versions.
pub async fn spawn_with_semantics(
    cluster: &Cluster,
    worker_id: &str,
    current: &str,
    supported: &str,
) -> Orchestrator {
    let mut command = command(cluster, worker_id);
    command
        .env("OLYMPUS_SEMANTICS_CURRENT", current)
        .env("OLYMPUS_SEMANTICS_SUPPORTED", supported);
    registered(cluster, command, worker_id).await
}

/// Runs a binary that must exit on its own, such as one with a refused configuration.
pub async fn exit_of(mut command: Command, within: Duration) -> ExitStatus {
    let child = command
        .stdout(Stdio::null())
        .spawn()
        .expect("spawn olympus-orchestrator");
    Orchestrator { child }.wait_exit(within).await
}
