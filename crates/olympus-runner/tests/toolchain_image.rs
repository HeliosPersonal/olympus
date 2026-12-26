//! The .NET agent image (AC-13, agent-delivery T13): it is built, and `olympus-runner checks`
//! runs in it as a non-root user on a read-only root file system. Needs Docker, and network to
//! the base image registries and `api.nuget.org`.

// reason: test code spawns docker and git
#![allow(clippy::disallowed_methods)]

use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use olympus_domain::evidence::{CheckReport, ExitKind};
use olympus_testkit::{git::temp_git_repo, new_id};
use serde_json::{Value, json};
use tempfile::TempDir;

const TAG: &str = "olympus-agent-dotnet:t13-test";
/// A cold runner pulls three base images and compiles the runner in the image.
const BUILD_LIMIT: Duration = Duration::from_secs(1_800);
const RUN_LIMIT: Duration = Duration::from_secs(900);
/// `dotnet test` with only the variables that the agent CLI passes to its commands, without `CI`.
const AGENT_TEST: &str = "git clone --quiet /in/input.bundle /work/plain && cd /work/plain && \
    env -i PATH=\"$PATH\" HOME=\"$HOME\" NUGET_PACKAGES=\"$NUGET_PACKAGES\" \
    DOTNET_CLI_HOME=\"$DOTNET_CLI_HOME\" DOTNET_ROOT=\"$DOTNET_ROOT\" \
    DOTNET_NOLOGO=\"$DOTNET_NOLOGO\" DOTNET_CLI_TELEMETRY_OPTOUT=\"$DOTNET_CLI_TELEMETRY_OPTOUT\" \
    NUGET_CERT_REVOCATION_MODE=\"$NUGET_CERT_REVOCATION_MODE\" \
    dotnet test --logger 'console;verbosity=normal'";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn pipe(mut stream: impl Read + Send + 'static) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        stream.read_to_end(&mut bytes).expect("read the output");
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

/// Runs docker to its end and returns its standard output.
fn docker(args: &[&str], limit: Duration) -> String {
    let mut child = Command::new("docker")
        .args(args)
        .current_dir(root())
        .env("DOCKER_BUILDKIT", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start docker");
    let out = pipe(child.stdout.take().expect("stdout"));
    let err = pipe(child.stderr.take().expect("stderr"));
    let end = Instant::now() + limit;
    let status = loop {
        if let Some(status) = child.try_wait().expect("poll docker") {
            break status;
        }
        if Instant::now() >= end {
            child.kill().expect("kill docker");
            panic!("docker did not end in {limit:?}: {args:?}");
        }
        thread::sleep(Duration::from_millis(200));
    };
    let (out, err) = (out.join().expect("stdout"), err.join().expect("stderr"));
    let tail: String = err
        .chars()
        .rev()
        .take(4_000)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    assert!(status.success(), "docker {args:?}: {status}\n{out}\n{tail}");
    out
}

/// A directory with `input.bundle` of the fixture and the envelope of the commands.
fn inputs(commands: &[&str]) -> TempDir {
    let (repo, commit) = temp_git_repo(&root().join("tests/fixtures/dotnet-checks"));
    let tree_of = repo.path.parent().expect("a work tree");
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(tree_of)
            .args(args)
            .output()
            .expect("run git");
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    let dir = TempDir::new().expect("inputs");
    let bundle = dir.path().join("input.bundle");
    git(&[
        "bundle",
        "create",
        "--quiet",
        bundle.to_str().expect("path"),
        "HEAD",
    ]);
    let id = new_id();
    let spec = json!({
        "project_id": id, "run_id": id, "step_id": id, "attempt_id": id,
        "bundle": {"artifact_id": id, "name": "input.bundle"},
        "commit_sha": commit,
        "tree_sha": git(&["rev-parse", "HEAD^{tree}"]),
        "commands": commands,
        "qa_paths": ["Tests/Acceptance/"],
        "command_timeout_seconds": 600,
        "deadline_seconds": 800,
    });
    std::fs::write(dir.path().join("envelope.json"), spec.to_string()).expect("envelope");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755))
            .expect("readable by the container user");
    }
    dir
}

#[test]
fn dotnet_image_builds_and_tests_a_fixture() {
    docker(
        &[
            "build",
            "-f",
            "images/agent/dotnet.Dockerfile",
            "-t",
            TAG,
            ".",
        ],
        BUILD_LIMIT,
    );
    let commands = [
        "dotnet --version",
        "git --version",
        "claude --version",
        "dotnet build",
        "dotnet test",
        AGENT_TEST,
    ];
    let dir = inputs(&commands);
    let mount = format!("{}:/in:ro", dir.path().display());
    let script = "cp /in/input.bundle /work/input.bundle && \
        olympus-runner checks --envelope /in/envelope.json >&2 && \
        cat /work/report/check-report.json";
    let name = format!("olympus-t13-{}", new_id().simple());
    let out = docker(
        &[
            "run",
            "--rm",
            "--name",
            &name,
            "--read-only",
            "--user",
            "10001",
            "--tmpfs",
            "/work:exec,mode=1777",
            "--tmpfs",
            "/home/agent:exec,mode=1777",
            "--tmpfs",
            "/tmp:exec,mode=1777",
            "--volume",
            &mount,
            "--entrypoint",
            "/bin/sh",
            TAG,
            "-c",
            script,
        ],
        RUN_LIMIT,
    );

    let report: CheckReport = serde_json::from_str(&out).expect("a report");
    for result in &report.results {
        assert_eq!(result.exit_kind, ExitKind::Ok, "{result:?}");
    }
    let said = |index: usize| report.results[index].stdout_tail.trim();
    assert_eq!(said(0), "10.0.405");
    assert!(said(1).starts_with("git version "), "{}", said(1));
    let versions: Value = serde_json::from_str(
        &std::fs::read_to_string(root().join("images/agent/cli-versions.json")).expect("versions"),
    )
    .expect("JSON");
    let claude = versions["claude_code"]["version"]
        .as_str()
        .expect("a version");
    assert!(said(2).starts_with(claude), "{}", said(2));
    let skipped = &report.results[4].skipped_tests;
    assert_eq!(skipped, &["Checks.Tests.DockerTests.NeedsDocker"]);
    let agent = said(5);
    assert!(
        agent.contains("Skipped Checks.Tests.DockerTests.NeedsDocker"),
        "{agent}"
    );
    assert!(
        agent.contains("Passed Checks.Tests.GreetingTests.Greets"),
        "{agent}"
    );
}
