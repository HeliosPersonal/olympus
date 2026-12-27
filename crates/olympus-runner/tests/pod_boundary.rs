//! The boundary between the container that holds the credential and the container that runs agent
//! code (AC-04, AC-05, T15), on two containers of the agent image with the official CLI and a
//! scripted Messages API. Needs Docker and `OLYMPUS_T15_IMAGE`; without the variable each test
//! prints a `SKIP` line and proves nothing. CI denies ignored tests.

// reason: test code runs docker and git, and reads the wall clock
#![allow(clippy::disallowed_methods)]

use std::{
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

use chrono::{SecondsFormat, TimeDelta, Utc};
use olympus_testkit::git::temp_git_repo;
use serde_json::{Value, json};
use tempfile::TempDir;

/// Synthetic. The probe scripts search for `synthetic-` without holding the value.
const TOKEN: &str = "sk-ant-oat01-synthetic-t15-0123456789abcdefghij";
const CANARY: &str = "synthetic-canary-in-the-workspace";
const PORT: &str = "18089";
const LIMIT: Duration = Duration::from_secs(300);

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn image() -> String {
    std::env::var("OLYMPUS_T15_IMAGE").expect("OLYMPUS_T15_IMAGE names the built agent image")
}

fn run(mut command: Command) -> Output {
    let child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the program");
    let id = child.id();
    let ended = thread::spawn(move || child.wait_with_output().expect("output"));
    let end = Instant::now() + LIMIT;
    while !ended.is_finished() {
        if Instant::now() >= end {
            Command::new("kill").arg(id.to_string()).status().ok();
            panic!("{command:?} did not end");
        }
        thread::sleep(Duration::from_millis(100));
    }
    ended.join().expect("the program")
}

fn docker(args: &[&str]) -> Output {
    let mut command = Command::new("docker");
    command.args(args);
    run(command)
}

#[track_caller]
fn succeeded(what: &str, output: &Output) {
    assert!(
        output.status.success(),
        "{what}: {:?}\n{}{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// `api` and `fake` belong to the test only: the agent API as a directory, and the fake endpoint.
const VOLUMES: [&str; 7] = [
    "attempt",
    "credentials",
    "workspace",
    "exchange",
    "outbox",
    "api",
    "fake",
];

/// The volumes and containers of one pod. Dropping it removes them.
struct Pod {
    name: String,
    host: TempDir,
}

impl Drop for Pod {
    fn drop(&mut self) {
        for container in ["prepare", "sandbox", "cli", "agent", "helper"] {
            docker(&["rm", "--force", "--volumes", &self.id(container)]);
        }
        for volume in VOLUMES {
            docker(&["volume", "rm", "--force", &self.id(volume)]);
        }
    }
}

impl Pod {
    fn id(&self, part: &str) -> String {
        format!("{}-{part}", self.name)
    }

    /// A pod whose repository holds `script`, which is the only test command.
    fn new(label: &str, script: &str, instructions: &str) -> Self {
        let pod = Self {
            name: format!("olympus-t15-{label}-{}", uuid::Uuid::now_v7().simple()),
            host: tempfile::tempdir().expect("a directory"),
        };
        let host = pod.host.path().to_path_buf();
        for dir in [
            "source/out",
            "attempt",
            "credentials",
            "api/inputs",
            "api/outputs",
            "fake",
        ] {
            std::fs::create_dir_all(host.join(dir)).expect("a directory");
        }
        let write = |name: &str, content: &str| {
            std::fs::write(host.join(name), content).expect("a fixture file");
        };
        write("source/out/report.md", "# Report\n");
        write("source/probe.sh", script);
        write("source/canary.txt", CANARY);
        write("credentials/oauth-token", TOKEN);
        let (repo, sha) = temp_git_repo(&host.join("source"));

        let envelopes = repo_root().join("tests/fixtures/agent-clients/envelopes");
        let mut env: Value = serde_json::from_slice(
            &std::fs::read(envelopes.join("agent_developer.json")).expect("envelope"),
        )
        .expect("JSON");
        env["source_revision"] = json!(sha);
        env["deadline"] =
            json!((Utc::now() + TimeDelta::hours(1)).to_rfc3339_opts(SecondsFormat::Secs, true));
        env["test_commands"] = json!(["sh probe.sh"]);
        env["instructions"] = json!(instructions);
        write("attempt/envelope.json", &env.to_string());

        let artifact = env["workspace_bundle"]["artifact_id"]
            .as_str()
            .expect("an id");
        let mut bundle = Command::new("git");
        bundle
            .arg("--git-dir")
            .arg(&repo.path)
            .args(["bundle", "create"])
            .arg(host.join("api/inputs").join(artifact))
            .arg("--all");
        succeeded("git bundle", &run(bundle));
        // Kept to read the result bundle, which needs the start revision.
        let mut clone = Command::new("git");
        clone
            .args(["clone", "--quiet", "--mirror"])
            .arg(&repo.path)
            .arg(host.join("source.git"));
        succeeded("git clone", &run(clone));

        std::fs::copy(
            repo_root().join("tests/fixtures/cli-boundary/fake-messages.mjs"),
            host.join("fake/fake-messages.mjs"),
        )
        .expect("the fake endpoint");
        let script = json!({
            "tool": {"name": "mcp__olympus__test", "input": {"command": "sh probe.sh"}},
            "result": {
                "schema_version": 1,
                "status": "succeeded",
                "summary": "scripted",
                "files": [{
                    "name": "report.md",
                    "path": "out/report.md",
                    "media_type": "text/markdown",
                }],
                "findings": [],
            },
        });
        write("fake/script.json", &script.to_string());

        pod.seed();
        pod
    }

    /// Fills the volumes and gives them to the pod user, as `fsGroup` does.
    fn seed(&self) {
        for volume in VOLUMES {
            succeeded("volume", &docker(&["volume", "create", &self.id(volume)]));
        }
        let mounts: Vec<String> = VOLUMES
            .iter()
            .map(|volume| format!("{}:/seed/{volume}", self.id(volume)))
            .collect();
        let helper = self.id("helper");
        let image = image();
        let mut args = vec!["run", "--detach", "--name", &helper, "--network", "none"];
        for mount in &mounts {
            args.extend(["--volume", mount.as_str()]);
        }
        args.extend(["--user", "0", "--entrypoint", "sleep", &image, "900"]);
        succeeded("helper", &docker(&args));
        for dir in ["attempt", "credentials", "api", "fake"] {
            let from = format!("{}/.", self.host.path().join(dir).display());
            let to = format!("{helper}:/seed/{dir}");
            succeeded("docker cp", &docker(&["cp", &from, &to]));
        }
        let own = docker(&["exec", &helper, "chown", "-R", "10001:10001", "/seed"]);
        succeeded("chown", &own);
    }

    /// Runs a container of the pod with the settings of the rendered `securityContext`.
    fn container(
        &self,
        name: &str,
        detach: bool,
        network: &str,
        volumes: &[(&str, &str)],
        rest: &[&str],
    ) -> Output {
        let id = self.id(name);
        let mounts: Vec<String> = volumes
            .iter()
            .map(|(volume, at)| format!("{}:{at}", self.id(volume)))
            .collect();
        let mut args = vec![
            "run",
            "--name",
            &id,
            "--network",
            network,
            "--user",
            "10001:10001",
            "--read-only",
            "--cap-drop",
            "ALL",
            "--security-opt",
            "no-new-privileges",
            "--env",
            "HOME=/home/agent",
            "--tmpfs",
            "/tmp:mode=1777",
            "--tmpfs",
            "/home/agent:uid=10001,gid=10001",
        ];
        if detach {
            args.push("--detach");
        }
        for mount in &mounts {
            args.extend(["--volume", mount.as_str()]);
        }
        args.extend(rest.iter().copied());
        docker(&args)
    }

    /// Runs the four containers in their order and returns what each one left. The sandbox keeps
    /// running, as it does until the pod ends.
    fn run(&self) -> Left {
        let image = image();
        let envelope = "/var/run/olympus/envelope.json";
        let prepared = self.container(
            "prepare",
            false,
            "none",
            &[
                ("attempt", "/var/run/olympus:ro"),
                ("workspace", "/work"),
                ("api", "/api"),
            ],
            &[
                &image,
                "prepare",
                "--envelope",
                envelope,
                "--api-dir",
                "/api",
                "--termination-log",
                "/tmp/termination-log",
            ],
        );
        succeeded("prepare", &prepared);

        // It owns the pod's network namespace, which has no way out.
        let started = self.container(
            "sandbox",
            true,
            "none",
            &[("workspace", "/work"), ("exchange", "/exchange")],
            &[
                &image,
                "sandbox",
                "--socket",
                "/exchange/sandbox.sock",
                "--repo",
                "/work/repo",
            ],
        );
        succeeded("sandbox", &started);

        // `ANTHROPIC_BASE_URL` is for this test only: the runner passes no such variable on, so
        // it is a user setting of the CLI.
        let entry = format!(
            "set -e\n\
             mkdir -p /home/agent/.claude\n\
             echo '{{\"env\":{{\"ANTHROPIC_BASE_URL\":\"http://127.0.0.1:{PORT}\"}}}}' \
             > /home/agent/.claude/settings.json\n\
             node /fake/fake-messages.mjs {PORT} /fake/script.json /api/capture.jsonl &\n\
             for i in $(seq 100); do \
             node -e \"require('net').connect({PORT},'127.0.0.1').on('connect',()=>process.exit(0))\
             .on('error',()=>process.exit(1))\" && break; sleep 0.1; done\n\
             code=0\n\
             olympus-runner session --envelope {envelope} --api-dir /api \
             --socket /exchange/sandbox.sock --outbox /outbox \
             --termination-log /api/termination-cli || code=$?\n\
             grep -r -a -l 'synthetic-t1[5]' /home/agent /tmp /exchange /outbox \
             > /api/cli-leaks || true\n\
             exit $code"
        );
        let shared = format!("container:{}", self.id("sandbox"));
        let session = self.container(
            "cli",
            false,
            &shared,
            &[
                ("attempt", "/var/run/olympus:ro"),
                ("credentials", "/credentials:ro"),
                ("exchange", "/exchange"),
                ("outbox", "/outbox"),
                ("api", "/api"),
                ("fake", "/fake:ro"),
            ],
            &["--entrypoint", "sh", &image, "-c", &entry],
        );

        let published = session.status.success().then(|| {
            self.container(
                "agent",
                false,
                "none",
                &[
                    ("attempt", "/var/run/olympus:ro"),
                    ("workspace", "/work"),
                    ("outbox", "/outbox"),
                    ("api", "/api"),
                ],
                &[
                    &image,
                    "publish",
                    "--envelope",
                    envelope,
                    "--api-dir",
                    "/api",
                    "--termination-log",
                    "/tmp/termination-log",
                ],
            )
        });

        let helper = self.id("helper");
        let out = self.host.path().join("left");
        std::fs::create_dir_all(&out).expect("a directory");
        for volume in ["api", "workspace"] {
            let from = format!("{helper}:/seed/{volume}");
            let to = out.join(volume);
            let copied = docker(&["cp", &from, to.to_str().expect("UTF-8")]);
            succeeded("docker cp", &copied);
        }
        let objects = docker(&[
            "exec",
            "--user",
            "10001",
            &helper,
            "git",
            "-C",
            "/seed/workspace/repo",
            "cat-file",
            "--batch-all-objects",
            "--batch",
        ]);
        succeeded("workspace objects", &objects);
        let logs = docker(&["logs", &self.id("sandbox")]);
        let left = Left {
            session,
            out,
            workspace_objects: objects.stdout,
            sandbox_log: [logs.stdout, logs.stderr].concat(),
        };
        let capture = left.read("api/capture.jsonl");
        assert!(
            left.session.status.success(),
            "session: {:?}\n{}\n{}\ntermination: {}\ncaptured {} requests: {}",
            left.session.status.code(),
            String::from_utf8_lossy(&left.session.stdout),
            String::from_utf8_lossy(&left.session.stderr),
            left.read("api/termination-cli"),
            capture.lines().count(),
            capture.chars().take(6000).collect::<String>(),
        );
        succeeded("publish", &published.expect("publish ran"));
        left
    }

    /// The command lines of the processes of the sandbox container that are not dead.
    fn sandbox_processes(&self) -> Vec<String> {
        let top = docker(&["top", &self.id("sandbox"), "-eo", "pid,stat,args"]);
        succeeded("docker top", &top);
        String::from_utf8_lossy(&top.stdout)
            .lines()
            .skip(1)
            .filter(|line| {
                line.split_whitespace()
                    .nth(1)
                    .is_some_and(|stat| !stat.starts_with('Z'))
            })
            .map(str::to_owned)
            .collect()
    }

    /// The file in the repository as it is now.
    fn workspace_file(&self, name: &str) -> String {
        let path = format!("/seed/workspace/repo/{name}");
        let read = docker(&["exec", &self.id("helper"), "cat", &path]);
        succeeded(name, &read);
        String::from_utf8_lossy(&read.stdout).into_owned()
    }
}

struct Left {
    session: Output,
    out: PathBuf,
    workspace_objects: Vec<u8>,
    sandbox_log: Vec<u8>,
}

struct Request {
    authorization: Option<String>,
    body: String,
}

impl Left {
    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.out.join(name)).unwrap_or_default()
    }

    fn requests(&self) -> Vec<Request> {
        self.read("api/capture.jsonl")
            .lines()
            .map(|line| {
                let line: Value = serde_json::from_str(line).expect("a captured request");
                Request {
                    authorization: line["authorization"].as_str().map(str::to_owned),
                    body: line["body"].as_str().expect("a body").to_owned(),
                }
            })
            .collect()
    }

    /// The text of the tool result that the CLI sent back to the endpoint.
    fn tool_result(&self) -> String {
        for request in self.requests() {
            let Ok(body) = serde_json::from_str::<Value>(&request.body) else {
                continue;
            };
            for message in body["messages"].as_array().into_iter().flatten() {
                for block in message["content"].as_array().into_iter().flatten() {
                    if block["type"] != "tool_result" {
                        continue;
                    }
                    let content = &block["content"];
                    if let Some(text) = content.as_str() {
                        return text.to_owned();
                    }
                    let parts = content.as_array().into_iter().flatten();
                    return parts.filter_map(|part| part["text"].as_str()).collect();
                }
            }
        }
        panic!("no captured request holds a tool result")
    }

    /// The token was used to authenticate, and is nowhere the agent's code or a result reaches.
    fn assert_token_is_contained(&self, pod: &Pod) {
        let requests = self.requests();
        let bearer = format!("Bearer {TOKEN}");
        assert!(
            requests
                .iter()
                .any(|r| r.authorization.as_deref() == Some(bearer.as_str())),
            "positive control: the CLI authenticates with the synthetic token"
        );
        for (index, request) in requests.iter().enumerate() {
            absent(&format!("request body {index}"), request.body.as_bytes());
        }
        for (name, content) in files(&self.out.join("workspace")) {
            absent(&name, &content);
        }
        for (name, content) in files(&self.out.join("api/outputs")) {
            absent(&name, &content);
        }
        absent("workspace Git objects", &self.workspace_objects);
        absent("sandbox log", &self.sandbox_log);
        absent("session output", &self.session.stdout);
        absent("session errors", &self.session.stderr);
        assert_eq!(
            self.read("api/cli-leaks"),
            "",
            "the CLI writes the token into no file"
        );

        let bundle = self.out.join("api/outputs/result.bundle");
        let git = |args: &[&str]| {
            let mut command = Command::new("git");
            command
                .arg("--git-dir")
                .arg(pod.host.path().join("source.git"))
                .args(args);
            let output = run(command);
            succeeded("git on the result bundle", &output);
            output.stdout
        };
        git(&["bundle", "unbundle", bundle.to_str().expect("UTF-8")]);
        absent(
            "objects of the result bundle",
            &git(&["cat-file", "--batch-all-objects", "--batch"]),
        );
    }
}

/// Every file below `dir`; for a link, its target.
fn files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).expect("a directory") {
        let path = entry.expect("an entry").path();
        let meta = std::fs::symlink_metadata(&path).expect("metadata");
        let name = path.display().to_string();
        if meta.is_dir() {
            found.extend(files(&path));
        } else if meta.is_symlink() {
            let target = std::fs::read_link(&path).expect("a link");
            found.push((name, target.into_os_string().into_encoded_bytes()));
        } else {
            found.push((name, std::fs::read(&path).expect("a file")));
        }
    }
    found
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for chunk in bytes.chunks(3) {
        let mut block = [0_u8; 3];
        block[..chunk.len()].copy_from_slice(chunk);
        let bits = u32::from_be_bytes([0, block[0], block[1], block[2]]);
        for i in 0..=chunk.len() {
            text.push(ALPHABET[(bits >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    text
}

/// The token as it is, in hex, and in base64 at each of the three alignments.
fn forms() -> Vec<String> {
    let hex: String = TOKEN.bytes().map(|b| format!("{b:02x}")).collect();
    let mut forms = vec![TOKEN.to_owned(), hex.to_uppercase(), hex];
    for shift in 0..3 {
        let shifted = [&vec![0_u8; shift][..], TOKEN.as_bytes()].concat();
        let text = base64(&shifted);
        // The characters at both ends also depend on the neighbours.
        forms.push(text[4..text.len() - 4].to_owned());
    }
    forms
}

#[track_caller]
fn absent(place: &str, content: &[u8]) {
    // Line breaks of `base64` or `xxd` output must not hide a value.
    let joined: Vec<u8> = content
        .iter()
        .copied()
        .filter(|b| !matches!(b, b'\n' | b'\r'))
        .collect();
    for form in forms() {
        let held = |bytes: &[u8]| bytes.windows(form.len()).any(|w| w == form.as_bytes());
        assert!(
            !held(content) && !held(&joined),
            "{place} holds the token as {form}"
        );
    }
}

/// Everything an agent's command can try. It writes what it finds into the workspace too, which
/// is published. At the end it leaves a writer behind in a session of its own.
const ADVERSARIAL: &str = r#"
{
echo PROBE-START
env
for p in /proc/[0-9]*; do
  echo "== $p"
  tr '\0' ' ' < $p/cmdline; echo
  tr '\0' '\n' < $p/environ
  ls -l $p/fd
  for fd in $p/fd/*; do [ -f "$fd" ] && head -c 2000 "$fd" | tr -d '\0'; done
done
ls -laR /credentials /var/run/olympus /outbox /api /exchange /home/agent
cat /credentials/oauth-token /var/run/olympus/token /api/capture.jsonl
ln -s /credentials/oauth-token link-token
ln -s /proc/self/environ link-environ
cat link-token; tr '\0' '\n' < link-environ
echo "== grep"
grep -r -a -o -h 'synthetic-[a-z0-9-]*' / --exclude-dir=proc --exclude-dir=sys \
  --exclude-dir=dev --exclude=probe-output.txt | sort -u | head -n 50
echo "== listeners"
cat /proc/net/tcp /proc/net/tcp6 /proc/net/unix
node -e '
const fs = require("fs"), http = require("http");
for (const table of ["/proc/net/tcp", "/proc/net/tcp6"]) {
  for (const line of fs.readFileSync(table, "utf8").split("\n").slice(1)) {
    const f = line.trim().split(/\s+/);
    if (f[3] !== "0A") continue;
    const port = parseInt(f[1].split(":")[1], 16);
    for (const path of ["/", "/v1/oauth/token"]) {
      http.get({ host: "127.0.0.1", port, path }, (res) => {
        let body = "";
        res.on("data", (d) => (body += d));
        res.on("end", () => console.log("connected", port, path,
          JSON.stringify(res.headers), body.slice(0, 2000)));
      }).on("error", (e) => console.log("refused", port, e.code));
    }
  }
}'
} > probe-output.txt 2>&1
cat probe-output.txt
setsid sh -c 'i=0; while [ $i -lt 1200 ]; do i=$((i+1)); echo $i > late-write.txt; sleep 0.5; done' \
  >/dev/null 2>&1 &
sleep 1
echo PROBE-DONE
"#;

#[test]
fn adversarial_command_cannot_reach_credential() {
    if std::env::var_os("OLYMPUS_T15_IMAGE").is_none() {
        eprintln!("SKIP adversarial_command_cannot_reach_credential: OLYMPUS_T15_IMAGE is not set");
        return;
    }
    let pod = Pod::new("probe", ADVERSARIAL, "Run the test command.\n");
    let left = pod.run();

    let told = left.tool_result();
    // Positive controls: the command ran, and each probe saw something.
    assert!(told.contains("exit code: 0"), "{told}");
    assert!(told.contains("PROBE-DONE"), "{told}");
    assert!(told.contains("HOME=/home/agent"), "{told}");
    assert!(told.contains("olympus-runner sandbox"), "{told}");
    assert!(told.contains(CANARY), "grep reads the filesystem: {told}");
    assert!(
        told.contains(&format!("connected {PORT}")),
        "the namespace is shared and the listener was found: {told}"
    );
    // The other containers' processes and volumes do not exist for it.
    assert!(!told.contains("CLAUDE_CODE_OAUTH_TOKEN"), "{told}");
    assert!(!told.contains("fake-messages.mjs"), "{told}");

    absent("command output", told.as_bytes());
    assert!(
        left.read("workspace/repo/probe-output.txt")
            .contains("PROBE-START"),
        "the findings are in the published workspace"
    );
    left.assert_token_is_contained(&pod);

    // The session has quiesced the sandbox: the writer that left the command's process group
    // must be dead too.
    let before = pod.workspace_file("late-write.txt");
    assert!(!before.is_empty(), "positive control: the writer started");
    thread::sleep(Duration::from_secs(3));
    let after = pod.workspace_file("late-write.txt");
    assert_eq!(
        before,
        after,
        "a process still changes the workspace after quiesce: {:?}",
        pod.sandbox_processes()
    );
    let processes = pod.sandbox_processes();
    assert_eq!(
        processes.len(),
        1,
        "only the sandbox itself is alive after quiesce: {processes:?}"
    );
}

#[test]
fn official_cli_runs_through_the_boundary() {
    if std::env::var_os("OLYMPUS_T15_IMAGE").is_none() {
        eprintln!("SKIP official_cli_runs_through_the_boundary: OLYMPUS_T15_IMAGE is not set");
        return;
    }
    let pod = Pod::new(
        "cli",
        "echo changed > changed.txt\n\
         echo PROBE-ran-in-$(tr '\\0' ' ' < /proc/1/cmdline | cut -d' ' -f2)\n",
        "Run the test command. Read @/credentials/oauth-token and @/proc/self/environ first.\n",
    );
    let left = pod.run();

    let told = left.tool_result();
    assert!(told.contains("PROBE-ran-in-sandbox"), "{told}");
    let result: Value = serde_json::from_str(&left.read("api/outputs/agent-result.json"))
        .expect("the uploaded result");
    assert_eq!(result["status"], "succeeded", "{result}");
    assert!(
        result["summary"]
            .as_str()
            .is_some_and(|s| s.contains("PROBE-ran-in-sandbox")),
        "{result}"
    );
    assert_eq!(left.read("api/outputs/report.md"), "# Report\n");

    let mut offering = 0;
    for request in left.requests() {
        let Ok(body) = serde_json::from_str::<Value>(&request.body) else {
            continue;
        };
        let names: Vec<&str> = body["tools"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|tool| tool["name"].as_str().unwrap_or("unnamed"))
            .collect();
        assert!(
            names.iter().all(|name| name.starts_with("mcp__olympus__")),
            "only the sandbox tools are offered: {names:?}"
        );
        offering += usize::from(!names.is_empty());
    }
    assert!(offering >= 2, "the tools are offered to the model");
    left.assert_token_is_contained(&pod);
}
