//! The commands of an isolated agent Job (AC-04, AC-05, T15), as the built binary: `prepare`,
//! `sandbox`, `session` and `publish` on a directory agent API and the replay runner.

// reason: test code spawns the binary and git, and reads the wall clock
#![allow(clippy::disallowed_methods)]

use std::{
    io::Read,
    os::unix::{fs::symlink, net::UnixStream},
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

use chrono::{SecondsFormat, TimeDelta, Utc};
use olympus_testkit::git::temp_git_repo;
use serde_json::{Value, json};
use tempfile::TempDir;

const TOKEN: &str = "fake-oauth-token-0123456789abcdef";
const LIMIT: Duration = Duration::from_secs(60);

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/agent-clients")
}

fn finish(mut command: Command) -> Output {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start olympus-runner");
    let end = Instant::now() + LIMIT;
    while child.try_wait().expect("poll").is_none() {
        if Instant::now() >= end {
            child.kill().expect("kill");
            panic!("olympus-runner did not end");
        }
        thread::sleep(Duration::from_millis(50));
    }
    child.wait_with_output().expect("output")
}

#[track_caller]
fn succeeded(command: &str, output: &Output) {
    assert_eq!(
        output.status.code(),
        Some(0),
        "{command}: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

struct Sidecar(Child);

impl Drop for Sidecar {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

/// The volumes of one pod, as directories.
struct Pod {
    root: TempDir,
}

impl Pod {
    fn new(report: &str) -> Self {
        // A socket path is limited to about 100 bytes.
        let root = tempfile::tempdir_in("/tmp").expect("root");
        for dir in [
            "work",
            "credentials",
            "home",
            "outbox",
            "exchange",
            "api/inputs",
            "source/out",
        ] {
            std::fs::create_dir_all(root.path().join(dir)).expect("a directory");
        }
        let pod = Self { root };
        std::fs::write(pod.path("credentials/oauth-token"), TOKEN).expect("a token");
        std::fs::write(pod.path("source/out/report.md"), report).expect("a report");
        let (repo, sha) = temp_git_repo(&pod.path("source"));

        let mut env: Value = serde_json::from_slice(
            &std::fs::read(fixtures().join("envelopes/agent_developer.json")).expect("envelope"),
        )
        .expect("JSON");
        env["source_revision"] = json!(sha);
        env["deadline"] =
            json!((Utc::now() + TimeDelta::hours(1)).to_rfc3339_opts(SecondsFormat::Secs, true));
        std::fs::write(pod.path("envelope.json"), env.to_string()).expect("envelope");
        let bundle = pod.path(&format!(
            "api/inputs/{}",
            env["workspace_bundle"]["artifact_id"]
                .as_str()
                .expect("an id")
        ));
        let made = Command::new("git")
            .arg("--git-dir")
            .arg(&repo.path)
            .args(["bundle", "create"])
            .arg(bundle)
            .arg("--all")
            .output()
            .expect("run git");
        assert!(made.status.success(), "git bundle");
        pod
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    fn command(&self, name: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_olympus-runner"));
        command
            .arg(name)
            .arg("--envelope")
            .arg(self.path("envelope.json"))
            .arg("--workdir")
            .arg(self.path("work"))
            .arg("--termination-log")
            .arg(self.path("termination-log"))
            .arg("--api-dir")
            .arg(self.path("api"));
        command
    }

    fn prepare(&self) {
        succeeded("prepare", &finish(self.command("prepare")));
        assert!(self.path("work/repo/out/report.md").is_file());
    }

    fn socket(&self) -> PathBuf {
        self.path("exchange/sandbox.sock")
    }

    fn sandbox(&self) -> Sidecar {
        let child = Command::new(env!("CARGO_BIN_EXE_olympus-runner"))
            .arg("sandbox")
            .arg("--socket")
            .arg(self.socket())
            .arg("--repo")
            .arg(self.path("work/repo"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start the sandbox");
        let mut sidecar = Sidecar(child);
        let end = Instant::now() + LIMIT;
        while UnixStream::connect(self.socket()).is_err() {
            if sidecar.0.try_wait().expect("poll").is_some() || Instant::now() >= end {
                sidecar.0.kill().ok();
                let mut told = String::new();
                if let Some(stderr) = sidecar.0.stderr.as_mut() {
                    stderr.read_to_string(&mut told).ok();
                }
                panic!("the sandbox does not listen: {told}");
            }
            thread::sleep(Duration::from_millis(20));
        }
        sidecar
    }

    fn session(&self) -> Output {
        let mut command = self.command("session");
        command
            .arg("--credentials")
            .arg(self.path("credentials"))
            .arg("--home")
            .arg(self.path("home"))
            .arg("--socket")
            .arg(self.socket())
            .arg("--outbox")
            .arg(self.path("outbox"))
            .arg("--replay")
            .arg(fixtures())
            .args(["--case", "success"]);
        finish(command)
    }

    fn publish(&self, extra: &[&str]) -> Output {
        let mut command = self.command("publish");
        command.arg("--outbox").arg(self.path("outbox")).args(extra);
        finish(command)
    }

    fn output(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::read(self.path("api/outputs").join(name)).ok()
    }

    /// A publish that must fail, and not because the command is unknown.
    fn publish_fails(&self, case: &str) {
        let output = self.publish(&[]);
        let told = String::from_utf8_lossy(&output.stderr);
        assert_ne!(output.status.code(), Some(0), "{case}");
        assert!(!told.contains("usage:"), "{case}: {told}");
        assert!(self.path("termination-log").is_file(), "{case}");
        assert_eq!(self.output("agent-result.json"), None, "{case}");
        assert_eq!(self.output("result.bundle"), None, "{case}");
    }
}

#[test]
fn session_then_publish_delivers_result() {
    let pod = Pod::new("# Report\n");
    pod.prepare();
    let _sandbox = pod.sandbox();
    succeeded("session", &pod.session());

    assert_eq!(pod.output("report.md"), Some(b"# Report\n".to_vec()));
    assert_eq!(
        pod.output("agent-result.json"),
        None,
        "publish uploads the result"
    );
    let outbox = std::fs::read(pod.path("outbox/agent-result.json")).expect("the outbox");
    let mcp = std::fs::read_to_string(pod.path("home/mcp.json")).expect("mcp.json");
    assert!(mcp.contains("olympus"), "{mcp}");

    // What the MCP tools would have written.
    std::fs::write(pod.path("work/repo/added.txt"), "new\n").expect("a change");
    succeeded("publish", &pod.publish(&[]));
    assert_eq!(pod.output("agent-result.json"), Some(outbox.clone()));
    assert!(pod.output("result.bundle").is_some_and(|b| !b.is_empty()));
    assert!(!String::from_utf8_lossy(&outbox).contains(TOKEN));

    // The session stopped the sandbox from taking more work.
    let mut stream = UnixStream::connect(pod.socket()).expect("the sandbox");
    std::io::Write::write_all(
        &mut stream,
        b"{\"op\":\"test\",\"command\":\"touch late\",\"timeout_ms\":5000}\n",
    )
    .expect("send");
    let mut reply = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(stream), &mut reply).expect("reply");
    assert!(reply.contains("refused"), "{reply}");
}

#[test]
fn publish_without_outbox_fails() {
    let pod = Pod::new("# Report\n");
    pod.prepare();
    pod.publish_fails("no file");

    let outside = pod.path("elsewhere.json");
    std::fs::write(&outside, "{}").expect("a file");
    symlink(&outside, pod.path("outbox/agent-result.json")).expect("a link");
    pod.publish_fails("a link");

    std::fs::remove_file(pod.path("outbox/agent-result.json")).expect("remove");
    std::fs::write(
        pod.path("outbox/agent-result.json"),
        vec![b'a'; 8 * 1024 * 1024 + 1],
    )
    .expect("a large file");
    pod.publish_fails("over 8 MiB");
}

#[test]
fn publish_never_reads_credentials() {
    let pod = Pod::new("# Report\n");
    pod.prepare();
    let result = br#"{"schema_version":1,"status":"succeeded","summary":"done","files":[],"findings":[],"data":null}"#;
    std::fs::write(pod.path("outbox/agent-result.json"), result).expect("the outbox");

    let credentials = pod.path("credentials");
    let refused = pod.publish(&["--credentials", credentials.to_str().expect("UTF-8")]);
    assert_eq!(
        refused.status.code(),
        Some(13),
        "publish takes no such flag"
    );
    assert_eq!(pod.output("agent-result.json"), None);

    std::fs::remove_dir_all(credentials).expect("no credential volume");
    succeeded("publish", &pod.publish(&[]));
    assert_eq!(pod.output("agent-result.json"), Some(result.to_vec()));
}

#[test]
fn concurrent_attempts_use_own_sockets() {
    let pods = [Pod::new("# First\n"), Pod::new("# Second\n")];
    for pod in &pods {
        pod.prepare();
    }
    let _sandboxes = [pods[0].sandbox(), pods[1].sandbox()];
    thread::scope(|scope| {
        let runs: Vec<_> = pods
            .iter()
            .map(|pod| scope.spawn(|| pod.session()))
            .collect();
        for run in runs {
            succeeded("session", &run.join().expect("a session"));
        }
    });
    assert_eq!(pods[0].output("report.md"), Some(b"# First\n".to_vec()));
    assert_eq!(pods[1].output("report.md"), Some(b"# Second\n".to_vec()));
}
