//! Acceptance tests for the security clarifications of the agent Job (AC-03, T3): the agent's
//! tree is untrusted, and so is what it asks the runner to publish.

// reason: test code may read the environment and the wall clock
#![allow(clippy::disallowed_methods)]

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};

use async_trait::async_trait;
use chrono::{DateTime, SecondsFormat, Utc};
use olympus_app::agent::{
    execute::ExecutionPorts,
    ports::{
        AgentApi, ArtifactSinkError, AttemptArtifacts, AttemptSpan, JobWorkspace, SpanSink,
        TurnSpan,
    },
};
use olympus_domain::{
    agent_contract::TaskEnvelope,
    clock::Clock,
    ids::ArtifactId,
    redact::{Redactor, SecretRegistry},
    workflow::step_result::ArtifactRef,
};
use olympus_integrations::agent::{
    ClaudeCodeClient, CommandOutput, CommandRunner, CommandSpec, FsWorkspaceFiles, GitJobWorkspace,
};
use olympus_runner::{EntrypointSettings, JobPorts, run_job};
use olympus_testkit::executable::write_executable;
use olympus_testkit::git::{GitDir, temp_git_repo};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

const SENTINEL: &str = "OLYMPUS_SENTINEL_a1b2c3d4e5f6";
const TOKEN: &str = "ghp_0123456789abcdefghijABCDEFGHIJ012345";

struct FixedClock(DateTime<Utc>);

impl Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        self.0
    }
}

fn now() -> DateTime<Utc> {
    "2026-12-14T10:00:00Z".parse().expect("test instant")
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/agent-clients")
}

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@olympus.invalid")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@olympus.invalid")
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// A source repository and the input bundle made from it.
struct Source {
    repo: GitDir,
    scratch: TempDir,
    bundle: PathBuf,
    start: String,
}

impl Source {
    /// `app.txt`, the file `success` produces, a committed secret and a committed gitlink.
    fn new() -> Self {
        let seed = TempDir::new().expect("seed");
        std::fs::write(seed.path().join("app.txt"), "one\n").expect("app");
        std::fs::write(seed.path().join("old.txt"), SENTINEL).expect("old");
        std::fs::create_dir_all(seed.path().join("out")).expect("out");
        std::fs::write(seed.path().join("out/report.md"), "# Report\n").expect("report");
        let (repo, first) = temp_git_repo(seed.path());
        let root = repo.path.parent().expect("work tree");
        std::fs::create_dir(root.join("vendor")).expect("vendor");
        let link = format!("160000,{first},vendor");
        git(root, &["update-index", "--add", "--cacheinfo", &link]);
        git(root, &["commit", "--quiet", "-m", "gitlink"]);
        git(root, &["checkout", "--quiet", "-b", "role"]);
        let start = git(root, &["rev-parse", "HEAD"]);
        let scratch = TempDir::new().expect("scratch");
        let bundle = scratch.path().join("workspace.bundle");
        let arg = bundle.to_str().expect("utf-8").to_owned();
        git(root, &["bundle", "create", &arg, "HEAD", "role"]);
        Self {
            repo,
            scratch,
            bundle,
            start,
        }
    }

    fn root(&self) -> &Path {
        self.repo.path.parent().expect("work tree")
    }

    /// Fetches an uploaded result bundle and returns its single new commit.
    fn accept(&self, bytes: &[u8]) -> String {
        let path = self.scratch.path().join("result.bundle");
        std::fs::write(&path, bytes).expect("result bundle");
        let arg = path.to_str().expect("utf-8");
        git(self.root(), &["bundle", "verify", "--quiet", arg]);
        git(self.root(), &["fetch", "--quiet", arg, "HEAD"]);
        let commit = git(self.root(), &["rev-parse", "FETCH_HEAD"]);
        let range = format!("{}..{commit}", self.start);
        assert_eq!(
            git(self.root(), &["rev-list", &range]),
            commit,
            "one commit"
        );
        let parent = format!("{commit}^");
        assert_eq!(git(self.root(), &["rev-parse", &parent]), self.start);
        commit
    }

    fn files(&self, commit: &str) -> Vec<String> {
        git(self.root(), &["ls-tree", "-r", "--name-only", commit])
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn envelope(&self) -> TaskEnvelope {
        let path = fixtures().join("envelopes/agent_developer.json");
        let mut env: TaskEnvelope =
            serde_json::from_slice(&std::fs::read(path).expect("envelope")).expect("envelope");
        env.source_revision = self.start.clone();
        env
    }
}

#[derive(Debug, Clone)]
struct Upload {
    name: String,
    bytes: Vec<u8>,
}

struct Api {
    bundle: PathBuf,
    uploads: Mutex<Vec<Upload>>,
    /// Where the input bundle was downloaded to.
    downloads: Mutex<Vec<PathBuf>>,
}

#[async_trait]
impl AttemptArtifacts for Api {
    async fn put(
        &self,
        name: &str,
        _media_type: &str,
        bytes: Vec<u8>,
    ) -> Result<ArtifactRef, ArtifactSinkError> {
        self.uploads.lock().expect("lock").push(Upload {
            name: name.into(),
            bytes,
        });
        Ok(ArtifactRef {
            artifact_id: ArtifactId(olympus_testkit::new_id()),
            name: name.into(),
        })
    }
}

#[async_trait]
impl AgentApi for Api {
    async fn download_input(
        &self,
        artifact: &ArtifactRef,
        dest: &Path,
    ) -> Result<(), ArtifactSinkError> {
        if artifact.name == "workspace.bundle" {
            std::fs::copy(&self.bundle, dest).expect("copy the bundle");
            self.downloads.lock().expect("lock").push(dest.into());
        } else {
            std::fs::write(dest, "input").expect("write input");
        }
        Ok(())
    }
}

struct NoSpans;

impl SpanSink for NoSpans {
    fn turn(&self, _: TurnSpan) {}
    fn attempt(&self, _: AttemptSpan) {}
}

type Edit = Box<dyn Fn(&Path) + Send + Sync>;

/// Stands for the CLI: changes the workspace and replies with one result.
struct Agent {
    edit: Edit,
    files: Value,
}

#[async_trait]
impl CommandRunner for Agent {
    async fn run(&self, spec: CommandSpec, _: Duration) -> std::io::Result<CommandOutput> {
        let stdout = if spec.args == ["--version"] {
            "2.1.355 (Claude Code)".to_owned()
        } else {
            (self.edit)(&spec.cwd);
            let body = json!({"schema_version":1,"status":"succeeded","summary":"Done.",
                "files":self.files,"findings":[]});
            json!({"type":"result","subtype":"success","is_error":false,"result":body.to_string()})
                .to_string()
        };
        Ok(CommandOutput {
            stdout: stdout.into_bytes(),
            stderr: String::new(),
            exit_code: Some(0),
            timed_out: false,
            truncated: false,
        })
    }
}

struct Job {
    root: TempDir,
    settings: EntrypointSettings,
    api: Arc<Api>,
    registry: Arc<SecretRegistry>,
    workspace: Arc<dyn JobWorkspace>,
}

impl Job {
    fn new(source: &Source, env: &TaskEnvelope) -> Self {
        let root = TempDir::new().expect("root");
        let dir = |name: &str| {
            let path = root.path().join(name);
            std::fs::create_dir_all(&path).expect("job dir");
            path
        };
        let settings = EntrypointSettings {
            envelope_path: root.path().join("envelope.json"),
            workdir: dir("work"),
            termination_log: root.path().join("termination-log"),
        };
        std::fs::write(
            &settings.envelope_path,
            serde_json::to_vec(env).expect("bytes"),
        )
        .expect("write envelope");
        let registry = Arc::new(SecretRegistry::new());
        registry.register("sentinel", SENTINEL);
        Self {
            root,
            settings,
            api: Arc::new(Api {
                bundle: source.bundle.clone(),
                uploads: Mutex::default(),
                downloads: Mutex::default(),
            }),
            registry,
            workspace: Arc::new(GitJobWorkspace::default()),
        }
    }

    async fn run(&self, files: Value, edit: impl Fn(&Path) + Send + Sync + 'static) -> i32 {
        let client = ClaudeCodeClient::new(
            Arc::new(Agent {
                edit: Box::new(edit),
                files,
            }),
            "claude".into(),
            self.root.path().join("state"),
            Vec::new(),
            Arc::new(FixedClock(now())),
        );
        let ports = JobPorts {
            execution: ExecutionPorts {
                client: Arc::new(client),
                redactor: Redactor {
                    registry: self.registry.clone(),
                },
                spans: Arc::new(NoSpans),
                artifacts: self.api.clone(),
                files: Arc::new(FsWorkspaceFiles),
                clock: Arc::new(FixedClock(now())),
            },
            api: self.api.clone(),
            workspace: self.workspace.clone(),
            registry: self.registry.clone(),
        };
        run_job(&self.settings, &ports).await
    }

    fn uploads(&self) -> Vec<Upload> {
        self.api.uploads.lock().expect("lock").clone()
    }

    fn upload(&self, name: &str) -> Option<Vec<u8>> {
        self.uploads()
            .into_iter()
            .find(|u| u.name == name)
            .map(|u| u.bytes)
    }

    fn names(&self) -> Vec<String> {
        self.uploads().into_iter().map(|u| u.name).collect()
    }

    /// Exit 12, `invalid_output`, and nothing but the transcript left the Job.
    fn assert_invalid_output(&self, code: i32, label: &str) {
        assert_eq!(code, 12, "{label}: {:?}", self.names());
        let log: Value = serde_json::from_slice(
            &std::fs::read(&self.settings.termination_log).expect("termination log"),
        )
        .expect("termination JSON");
        assert_eq!(
            log,
            json!({"failure":"invalid_output","reset_at":null}),
            "{label}"
        );
        let names = self.names();
        assert!(
            names.len() == 1 && names[0].starts_with("transcript-"),
            "{label}: {names:?}"
        );
    }
}

/// Configures `repo` so that any `git` command working in it runs `hook`.
fn plant(repo: &Path, hook: &Path) {
    let hook = hook.to_str().expect("utf-8");
    for (key, value) in [
        ("filter.planted.clean", hook),
        ("filter.planted.smudge", hook),
        ("core.fsmonitor", hook),
    ] {
        git(repo, &["config", key, value]);
    }
    std::fs::create_dir_all(repo.join(".git/info")).expect("info");
    std::fs::create_dir_all(repo.join(".git/hooks")).expect("hooks");
    std::fs::write(repo.join(".git/info/attributes"), "* filter=planted\n").expect("info");
    std::fs::write(repo.join(".gitattributes"), "* filter=planted\n").expect("attributes");
    for name in [
        "pre-commit",
        "post-commit",
        "post-index-change",
        "reference-transaction",
    ] {
        write_executable(
            &repo.join(".git/hooks").join(name),
            &format!("#!/bin/sh\n'{hook}' < /dev/null\n"),
        );
    }
}

/// A script that records that it ran, with a variable of the host.
fn marker_hook(dir: &Path) -> (PathBuf, PathBuf) {
    let marker = dir.join("marker");
    let hook = dir.join("hook.sh");
    write_executable(
        &hook,
        &format!(
            "#!/bin/sh\necho \"ran $CARGO_MANIFEST_DIR\" >> '{}'\ncat\n",
            marker.display()
        ),
    );
    (hook, marker)
}

fn assert_never_ran(marker: &Path) {
    assert!(
        !marker.exists(),
        "planted code ran: {:?}",
        std::fs::read_to_string(marker)
    );
}

#[tokio::test]
async fn planted_git_configuration_never_runs() {
    let source = Source::new();
    let mut env = source.envelope();
    env.inputs = vec![ArtifactRef {
        artifact_id: ArtifactId(olympus_testkit::new_id()),
        name: "brief.md".into(),
    }];
    let job = Job::new(&source, &env);
    let tools = TempDir::new().expect("tools");
    let (hook, marker) = marker_hook(tools.path());
    let code = job
        .run(json!([]), move |repo| {
            std::fs::write(repo.join("app.txt"), "agent\n").expect("edit");
            // The agent commits, then keeps editing.
            git(repo, &["commit", "--quiet", "-am", "agent commit"]);
            std::fs::write(repo.join("new.txt"), "later\n").expect("add");
            plant(repo, &hook);
            std::fs::remove_file(repo.join(".git/info/exclude")).ok();
        })
        .await;
    assert_never_ran(&marker);
    assert_eq!(code, 0);

    let bytes = job.upload("result.bundle").expect("a result bundle");
    let commit = source.accept(&bytes);
    let show = |path: &str| git(source.root(), &["show", &format!("{commit}:{path}")]);
    assert_eq!(show("app.txt"), "agent");
    assert_eq!(show("new.txt"), "later");
    assert_eq!(
        git(source.root(), &["log", "-1", "--format=%s", &commit]),
        "olympus: implement iteration 0"
    );
    let files = source.files(&commit);
    assert!(
        !files.iter().any(|f| f.starts_with(".olympus/")),
        "{files:?}"
    );
}

#[tokio::test]
async fn nested_repository_is_a_new_gitlink() {
    let source = Source::new();
    let job = Job::new(&source, &source.envelope());
    let tools = TempDir::new().expect("tools");
    let (hook, marker) = marker_hook(tools.path());
    let code = job
        .run(json!([]), move |repo| {
            let nested = repo.join("nested");
            std::fs::create_dir(&nested).expect("nested");
            git(&nested, &["init", "--quiet"]);
            std::fs::write(nested.join("a.txt"), "a\n").expect("file");
            git(&nested, &["add", "a.txt"]);
            git(&nested, &["commit", "--quiet", "-m", "nested"]);
            std::fs::write(nested.join("a.txt"), "changed\n").expect("dirty");
            plant(&nested, &hook);
        })
        .await;
    assert_never_ran(&marker);
    job.assert_invalid_output(code, "gitlink");
}

/// A label and the change that plants a registered value.
type Leak = (&'static str, fn(&Path));

#[tokio::test]
async fn registered_secret_in_the_result_commit_is_invalid_output() {
    let source = Source::new();
    let cases: [Leak; 3] = [
        ("new blob", |repo| {
            std::fs::write(repo.join("leak.txt"), format!("key={SENTINEL}\n")).expect("leak");
        }),
        ("changed binary blob", |repo| {
            let mut bytes = vec![0xff, 0xfe, 0x00];
            bytes.extend_from_slice(SENTINEL.as_bytes());
            std::fs::write(repo.join("app.txt"), bytes).expect("leak");
        }),
        ("path", |repo| {
            std::fs::write(repo.join(SENTINEL), "x\n").expect("leak");
        }),
    ];
    for (label, edit) in cases {
        let job = Job::new(&source, &source.envelope());
        let code = job.run(json!([]), edit).await;
        job.assert_invalid_output(code, label);
    }

    // An untouched secret and an unregistered token that only a pattern knows both pass.
    let job = Job::new(&source, &source.envelope());
    let code = job
        .run(json!([]), |repo| {
            std::fs::write(repo.join("app.txt"), format!("{TOKEN}\n")).expect("edit");
        })
        .await;
    assert_eq!(code, 0);
    source.accept(&job.upload("result.bundle").expect("a result bundle"));
}

/// Bytes that `git` cannot compress away.
fn noise(len: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_u32;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state.to_le_bytes()[0]
        })
        .collect()
}

#[tokio::test]
async fn bundle_over_the_cap_is_invalid_output() {
    let source = Source::new();
    let edit = |repo: &Path| {
        std::fs::write(repo.join("big.bin"), noise(100_000)).expect("big");
    };
    let mut job = Job::new(&source, &source.envelope());
    job.workspace = Arc::new(GitJobWorkspace::with_limits(
        Duration::from_secs(600),
        16_384,
    ));
    let code = job.run(json!([]), edit).await;
    job.assert_invalid_output(code, "over the cap");

    let mut job = Job::new(&source, &source.envelope());
    job.workspace = Arc::new(GitJobWorkspace::with_limits(
        Duration::from_secs(600),
        1_000_000,
    ));
    assert_eq!(job.run(json!([]), edit).await, 0);
    assert!(job.upload("result.bundle").is_some());
}

fn file(name: &str, path: &str, media_type: &str) -> Value {
    json!({"name":name,"path":path,"media_type":media_type})
}

fn write_outputs(repo: &Path) {
    std::fs::write(repo.join("out/a"), "a\n").expect("a");
    std::fs::write(repo.join("out/b"), "b\n").expect("b");
}

#[tokio::test]
async fn reserved_and_repeated_produced_names_are_invalid_output() {
    let source = Source::new();
    let text = "text/plain";
    let one = |name: &str, media_type: &str| vec![file(name, "out/a", media_type)];
    let cases = [
        (
            "repeated",
            vec![file("x", "out/a", text), file("x", "out/b", text)],
        ),
        ("result.bundle", one("result.bundle", text)),
        ("agent-result.json", one("agent-result.json", text)),
        ("transcript", one("transcript-x.jsonl", text)),
        ("bundle type", one("x", "application/x-git-bundle")),
        (
            "transcript type",
            one("x", "application/x-olympus-transcript"),
        ),
        (
            "olympus type",
            one("x", "application/vnd.olympus.other+json"),
        ),
    ];
    for (label, files) in cases {
        let job = Job::new(&source, &source.envelope());
        let code = job.run(Value::Array(files), write_outputs).await;
        job.assert_invalid_output(code, label);
    }

    let job = Job::new(&source, &source.envelope());
    let near = json!([
        file("transcript.jsonl", "out/a", "application/vnd.olympusx"),
        file("result.bundle.txt", "out/b", text),
    ]);
    assert_eq!(job.run(near, write_outputs).await, 0);
    assert!(job.upload("transcript.jsonl").is_some());
    assert!(job.upload("result.bundle.txt").is_some());
}

#[tokio::test]
async fn binary_produced_files_are_checked_on_raw_bytes() {
    let source = Source::new();
    let files = json!([
        file("clean.bin", "out/clean.bin", "application/octet-stream"),
        file("dirty.bin", "out/dirty.bin", "application/octet-stream"),
    ]);
    // The outputs are ignored by git, so only the produced-file check can see them.
    let edit = |dirty: bool| {
        move |repo: &Path| {
            std::fs::write(repo.join(".gitignore"), "*.bin\n").expect("ignore");
            std::fs::write(repo.join("out/clean.bin"), [0xff, 0x00, 0xfe]).expect("clean");
            let mut bytes = vec![0xff, 0x00];
            if dirty {
                bytes.extend_from_slice(SENTINEL.as_bytes());
            }
            std::fs::write(repo.join("out/dirty.bin"), bytes).expect("dirty");
        }
    };
    let job = Job::new(&source, &source.envelope());
    let code = job.run(files.clone(), edit(true)).await;
    job.assert_invalid_output(code, "secret in a binary file");

    let job = Job::new(&source, &source.envelope());
    assert_eq!(job.run(files, edit(false)).await, 0);
    assert_eq!(job.upload("clean.bin"), Some(vec![0xff, 0x00, 0xfe]));
    assert_eq!(job.upload("dirty.bin"), Some(vec![0xff, 0x00]));
}

#[tokio::test]
async fn result_uses_a_fresh_input_bundle() {
    let source = Source::new();
    for planted in ["overwritten", "linked"] {
        let job = Job::new(&source, &source.envelope());
        let victim = job.root.path().join("victim");
        std::fs::write(&victim, "untouched").expect("victim");
        let target = victim.clone();
        let code = job
            .run(json!([]), move |repo| {
                std::fs::write(repo.join("app.txt"), "agent\n").expect("edit");
                let first = repo.with_file_name("workspace.bundle");
                assert!(!first.exists(), "removed after the clone");
                if planted == "linked" {
                    symlink(&target, &first).expect("planted link");
                } else {
                    std::fs::write(&first, "not a bundle").expect("planted file");
                }
            })
            .await;
        assert_eq!(code, 0, "{planted}");
        source.accept(&job.upload("result.bundle").expect("a result bundle"));
        assert_eq!(
            std::fs::read_to_string(&victim).expect("victim"),
            "untouched"
        );

        let downloads = job.api.downloads.lock().expect("lock").clone();
        let [_, second] = downloads.as_slice() else {
            panic!("{planted}: two downloads, got {downloads:?}");
        };
        let name = |path: &Path| {
            path.file_name()
                .expect("a name")
                .to_string_lossy()
                .into_owned()
        };
        assert_eq!(second.parent(), Some(job.settings.workdir.as_path()));
        assert!(name(second).starts_with("result-input-"), "{second:?}");
        assert!(name(second).ends_with(".bundle"), "{second:?}");
        let left: Vec<String> = std::fs::read_dir(&job.settings.workdir)
            .expect("workdir")
            .map(|entry| name(&entry.expect("an entry").path()))
            .filter(|name| name.starts_with("result-input-"))
            .collect();
        assert!(left.is_empty(), "{planted}: {left:?}");
    }
}

const OAUTH_TOKEN: &str = "fake-oauth-token-0123456789abcdef";
const AGENT_TOKEN: &str = "fake-agent-token-0123456789abcdef";

/// Everything the built binary needs, with a fake `claude` and a logging `git` first on its
/// `PATH`.
struct Bench {
    root: TempDir,
    source: Source,
    env: TaskEnvelope,
}

impl Bench {
    /// `answer` is what the fake `claude` does after it read its prompt; `{root}` is replaced.
    fn new(answer: &str) -> Self {
        let source = Source::new();
        let root = TempDir::new().expect("root");
        let path = |name: &str| root.path().join(name);
        for dir in ["bin", "work", "mounted", "home", "host-home", "api/inputs"] {
            std::fs::create_dir_all(path(dir)).expect("dir");
        }
        let real_git = std::env::split_paths(&std::env::var_os("PATH").expect("PATH"))
            .map(|dir| dir.join("git"))
            .find(|git| git.is_file())
            .expect("git on PATH");
        let log = root.path().display().to_string();
        write_executable(
            &path("bin/git"),
            &format!(
                "#!/bin/sh\n{{ echo \"ARGS $*\" | tr '\\n' ' '; echo; env; echo END; }} >> '{log}/git.log'\n\
                 exec '{}' \"$@\"\n",
                real_git.display()
            ),
        );
        write_executable(
            &path("bin/claude"),
            &format!(
                "#!/bin/sh\n\
                 if [ \"$1\" = --version ]; then echo '2.1.355 (Claude Code)'; exit 0; fi\n\
                 printf '%s' \"$HOME\" > '{log}/claude-home'\n\
                 env > '{log}/claude-env'\n\
                 cat > '{log}/claude-stdin'\n\
                 previous=\n\
                 for argument in \"$@\"; do\n\
                 [ \"$previous\" = --append-system-prompt-file ] && cp \"$argument\" '{log}/claude-system'\n\
                 previous=$argument\n\
                 done\n\
                 {}\n",
                answer.replace("{root}", &log)
            ),
        );

        let mut env = source.envelope();
        env.deadline = Utc::now() + chrono::Duration::hours(1);
        let bundle = env.workspace_bundle.clone().expect("bundle");
        std::fs::copy(
            &source.bundle,
            path("api/inputs").join(bundle.artifact_id.to_string()),
        )
        .expect("input bundle");
        let mut raw = serde_json::to_value(&env).expect("value");
        raw["deadline"] = json!(env.deadline.to_rfc3339_opts(SecondsFormat::Secs, true));
        std::fs::write(path("envelope.json"), raw.to_string()).expect("envelope");
        std::fs::write(path("agent-token"), format!("{AGENT_TOKEN}\n")).expect("agent token");
        Self { root, source, env }
    }

    /// A `claude` that changes a file and succeeds.
    fn succeeding() -> Self {
        Self::new(&format!("echo agent > app.txt\n{}", replay("success")))
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    /// Mounts the OAuth token as Kubernetes does: through links to a dated directory.
    fn mount_token(&self) {
        self.mount_value(OAUTH_TOKEN);
    }

    fn mount_value(&self, token: &str) {
        let mounted = self.path("mounted");
        std::fs::create_dir(mounted.join("..2026_12_14")).expect("data directory");
        std::fs::write(
            mounted.join("..2026_12_14/oauth-token"),
            format!("{token}\n"),
        )
        .expect("token");
        symlink("..2026_12_14", mounted.join("..data")).expect("data link");
        symlink("..data/oauth-token", mounted.join("oauth-token")).expect("file link");
    }

    /// Runs the binary with the flags that select its agent API.
    fn run(&self, api: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_olympus-runner"))
            .env_clear()
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.path("bin").display()),
            )
            .env("HOME", self.path("host-home"))
            .env("OLYMPUS_T3_CANARY", "host-only")
            .env("CLAUDE_CODE_OAUTH_TOKEN", "fake-token-of-the-host")
            // Nothing listens there, and the agent API is never behind the proxy.
            .env("HTTP_PROXY", "http://127.0.0.1:1")
            .arg("run")
            .arg("--envelope")
            .arg(self.path("envelope.json"))
            .arg("--workdir")
            .arg(self.path("work"))
            .arg("--credentials")
            .arg(self.path("mounted"))
            .arg("--home")
            .arg(self.path("home"))
            .arg("--termination-log")
            .arg(self.path("termination-log"))
            .args(api)
            .output()
            .expect("run olympus-runner")
    }

    fn run_on_directory(&self) -> Output {
        self.run(&["--api-dir", self.path("api").to_str().expect("utf-8")])
    }

    fn run_on_http(&self, api: &AgentServer) -> Output {
        let token = self.path("agent-token");
        self.run(&[
            "--api-url",
            &api.url(),
            "--token-file",
            token.to_str().expect("utf-8"),
        ])
    }

    fn assert_exit(&self, output: &Output, code: i32, failure: &str) {
        assert_eq!(output.status.code(), Some(code), "{}", stderr(output));
        let log = std::fs::read(self.path("termination-log")).expect("termination log");
        let log: Value = serde_json::from_slice(&log).expect("termination JSON");
        assert_eq!(log, json!({"failure": failure, "reset_at": null}));
    }

    fn input_path(&self) -> String {
        let bundle = self.env.workspace_bundle.as_ref().expect("bundle");
        format!(
            "/api/v1/agent/attempts/{}/inputs/{}",
            self.env.attempt_id, bundle.artifact_id
        )
    }
}

/// The command that prints a stream fixture.
fn replay(case: &str) -> String {
    let path = fixtures().join(format!("claude/{case}.jsonl"));
    format!("cat '{}'", path.display())
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Every file below `dir`, links followed to files only.
fn files_below(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).expect("read a directory") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            files.extend(files_below(&path));
        } else {
            files.push(path);
        }
    }
    files
}

/// Knows both tokens and their encoded forms.
fn tokens() -> SecretRegistry {
    let registry = SecretRegistry::new();
    registry.register("credential", OAUTH_TOKEN);
    registry.register("agent_token", AGENT_TOKEN);
    registry
}

#[derive(Debug, Clone)]
struct Sent {
    method: String,
    path: String,
    /// Names in lower case.
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Sent {
    fn header(&self, name: &str) -> Option<&str> {
        let found = self.headers.iter().find(|(known, _)| known == name);
        found.map(|(_, value)| value.as_str())
    }
}

/// The status line, the headers and the body of an answer.
type Reply = (&'static str, Vec<String>, Vec<u8>);

/// An agent API on a local socket: one request per connection.
struct AgentServer {
    address: SocketAddr,
    sent: Arc<Mutex<Vec<Sent>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl AgentServer {
    fn start(reply: impl Fn(&Sent) -> Reply + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = listener.local_addr().expect("address");
        let sent = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (seen, stopped) = (sent.clone(), stop.clone());
        let thread = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if stopped.load(Ordering::SeqCst) {
                    return;
                }
                let mut stream = stream.expect("a connection");
                let Some(request) = read_request(&stream) else {
                    continue;
                };
                let (status, headers, body) = reply(&request);
                seen.lock().expect("lock").push(request);
                let mut head = format!(
                    "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n",
                    body.len()
                );
                for header in headers {
                    head.push_str(&header);
                    head.push_str("\r\n");
                }
                head.push_str("\r\n");
                // A client that went away shows in the recorded requests.
                stream.write_all(head.as_bytes()).ok();
                stream.write_all(&body).ok();
            }
        });
        Self {
            address,
            sent,
            stop,
            thread: Some(thread),
        }
    }

    /// Serves the input bundle and accepts every upload.
    fn serving(bundle: Vec<u8>) -> Self {
        Self::start(move |request| {
            if request.method == "GET" {
                let digest: String = Sha256::digest(&bundle)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect();
                let etag = format!("etag: \"sha256-{digest}\"");
                return ("200 OK", vec![etag], bundle.clone());
            }
            let name = request.header("x-olympus-artifact-name").unwrap_or("");
            let answer = json!({"artifact": {"id": olympus_testkit::new_id(), "name": name}});
            (
                "201 Created",
                vec!["content-type: application/json".to_owned()],
                answer.to_string().into_bytes(),
            )
        })
    }

    fn url(&self) -> String {
        format!("http://{}", self.address)
    }

    fn sent(&self) -> Vec<Sent> {
        self.sent.lock().expect("lock").clone()
    }
}

impl Drop for AgentServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wakes the accept loop.
        TcpStream::connect(self.address).ok();
        if let Some(thread) = self.thread.take() {
            thread.join().ok();
        }
    }
}

/// `None` for a connection without a request.
fn read_request(stream: &TcpStream) -> Option<Sent> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut words = line.split_whitespace();
    let (method, path) = (words.next()?.to_owned(), words.next()?.to_owned());
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let Some((name, value)) = line.trim_end().split_once(':') else {
            break;
        };
        headers.push((name.to_ascii_lowercase(), value.trim().to_owned()));
    }
    let mut sent = Sent {
        method,
        path,
        headers,
        body: Vec::new(),
    };
    let length = sent.header("content-length").unwrap_or("0");
    sent.body = vec![0; length.parse().ok()?];
    reader.read_exact(&mut sent.body).ok()?;
    Some(sent)
}

#[test]
fn binary_gives_the_cli_the_oauth_token() {
    let bench = Bench::succeeding();
    bench.mount_token();
    let output = bench.run_on_directory();
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));

    let seen = std::fs::read_to_string(bench.path("claude-env")).expect("environment");
    let tokens_seen: Vec<&str> = seen
        .lines()
        .filter_map(|line| line.strip_prefix("CLAUDE_CODE_OAUTH_TOKEN="))
        .collect();
    assert_eq!(tokens_seen, [OAUTH_TOKEN]);

    let outputs = files_below(&bench.path("api/outputs"));
    assert!(!outputs.is_empty(), "the Job published something");
    let copies: Vec<PathBuf> = [bench.path("home"), bench.path("host-home")]
        .iter()
        .flat_map(|dir| files_below(dir))
        .chain(outputs)
        .filter(|path| tokens().found_in(&std::fs::read(path).expect("read a file")))
        .collect();
    assert!(copies.is_empty(), "{copies:?}");
}

#[test]
fn binary_never_publishes_the_tokens() {
    // A leaky client: both tokens go to stderr and into the stream.
    let leak = "agent=$(cat '{root}/agent-token')\n\
         echo \"$CLAUDE_CODE_OAUTH_TOKEN $agent\" >&2\n\
         printf '{\"type\":\"system\",\"subtype\":\"note\",\"text\":\"%s %s\"}\\n' \
         \"$CLAUDE_CODE_OAUTH_TOKEN\" \"$agent\"\n";
    for (code, rest) in [
        (0, format!("echo agent > app.txt\n{}", replay("success"))),
        (1, "exit 1".to_owned()),
    ] {
        let bench = Bench::new(&format!("{leak}{rest}"));
        bench.mount_token();
        let bundle = std::fs::read(&bench.source.bundle).expect("input bundle");
        let api = AgentServer::serving(bundle);
        let output = bench.run_on_http(&api);
        assert_eq!(output.status.code(), Some(code), "{}", stderr(&output));

        let sent = api.sent();
        let expected = format!("Bearer {AGENT_TOKEN}");
        assert!(
            sent.iter()
                .all(|request| request.header("authorization") == Some(&expected))
        );
        let uploads: Vec<&Sent> = sent.iter().filter(|r| r.method == "POST").collect();
        let transcript = uploads
            .iter()
            .find(|upload| {
                let name = upload.header("x-olympus-artifact-name");
                name.is_some_and(|name| name.starts_with("transcript-"))
            })
            .expect("an uploaded transcript");
        let transcript = String::from_utf8_lossy(&transcript.body);
        for marker in ["[REDACTED:credential]", "[REDACTED:agent_token]"] {
            assert!(transcript.contains(marker), "{transcript}");
        }

        let read = |name: &str| std::fs::read(bench.path(name)).expect("a record");
        let mut places = vec![
            ("the prompt".to_owned(), read("claude-stdin")),
            ("the system prompt".to_owned(), read("claude-system")),
            ("stdout".to_owned(), output.stdout.clone()),
            ("stderr".to_owned(), output.stderr.clone()),
        ];
        assert!(!places[0].1.is_empty() && !places[1].1.is_empty());
        if code == 0 {
            assert!(uploads.len() >= 4, "transcript, report, bundle and result");
        } else {
            assert!(!output.stderr.is_empty(), "the failure is logged");
            places.push(("the termination log".to_owned(), read("termination-log")));
        }
        for upload in uploads {
            let name = upload.header("x-olympus-artifact-name").unwrap_or("?");
            places.push((name.to_owned(), upload.body.clone()));
        }
        for (place, bytes) in places {
            assert!(
                !tokens().found_in(&bytes),
                "exit {code}: a token is in {place}"
            );
        }
    }
}

#[test]
fn binary_needs_exactly_one_agent_api() {
    let bench = Bench::succeeding();
    let directory = bench.path("api");
    let directory = directory.to_str().expect("utf-8");
    let token = bench.path("agent-token");
    let token = token.to_str().expect("utf-8");
    let api = AgentServer::serving(Vec::new());
    let url = api.url();
    for (label, flags) in [
        ("neither", vec![]),
        (
            "both",
            vec![
                "--api-dir",
                directory,
                "--api-url",
                &url,
                "--token-file",
                token,
            ],
        ),
        ("no token file", vec!["--api-url", &url]),
    ] {
        std::fs::remove_file(bench.path("termination-log")).ok();
        let output = bench.run(&flags);
        println!("{label}: {}", stderr(&output));
        bench.assert_exit(&output, 13, "configuration");
    }
    assert!(api.sent().is_empty());
    assert!(!bench.path("claude-stdin").exists(), "the CLI never ran");
}

#[test]
fn binary_refuses_tokens_that_are_too_short_to_redact() {
    let short = "fake-7b";
    for (label, oauth, agent) in [
        ("OAuth token", short, AGENT_TOKEN),
        ("agent token", OAUTH_TOKEN, short),
    ] {
        let bench = Bench::succeeding();
        bench.mount_value(oauth);
        std::fs::write(bench.path("agent-token"), format!("{agent}\n")).expect("agent token");
        let bundle = std::fs::read(&bench.source.bundle).expect("input bundle");
        let api = AgentServer::serving(bundle);
        let output = bench.run_on_http(&api);
        println!("{label}: {}", stderr(&output));
        bench.assert_exit(&output, 13, "configuration");
        assert!(!stderr(&output).contains(short), "{label} is in the log");
        assert!(api.sent().is_empty(), "{label}: nothing is sent");
        assert!(!bench.path("claude-stdin").exists(), "the CLI never ran");
    }

    // Eight bytes are enough.
    let bench = Bench::succeeding();
    std::fs::write(bench.path("agent-token"), "fake-8by\n").expect("agent token");
    let bundle = std::fs::read(&bench.source.bundle).expect("input bundle");
    let api = AgentServer::serving(bundle);
    let output = bench.run_on_http(&api);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(
        api.sent()[0].header("authorization"),
        Some("Bearer fake-8by")
    );
}

#[test]
fn binary_uses_the_http_api() {
    let bench = Bench::succeeding();
    let api = AgentServer::start(|_| {
        (
            "404 Not Found",
            vec!["content-type: application/json".to_owned()],
            br#"{"error":{"code":"artifact_not_found"}}"#.to_vec(),
        )
    });
    let output = bench.run_on_http(&api);
    bench.assert_exit(&output, 1, "execution");
    let sent = api.sent();
    let [request] = sent.as_slice() else {
        panic!("one request, got {sent:?}");
    };
    assert_eq!(request.method, "GET");
    assert_eq!(request.path, bench.input_path());
    let bearer = format!("Bearer {AGENT_TOKEN}");
    assert_eq!(request.header("authorization"), Some(bearer.as_str()));
    assert!(!tokens().found_in(&output.stderr));
}

/// A finished run of the built binary on a directory.
struct Binary {
    root: TempDir,
    source: Source,
}

impl Binary {
    fn run() -> Self {
        let bench = Bench::succeeding();
        let output = bench.run_on_directory();
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        Self {
            root: bench.root,
            source: bench.source,
        }
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.root.path().join(name)).expect("record")
    }
}

#[test]
fn binary_gives_the_cli_the_home_it_was_told() {
    let binary = Binary::run();
    assert_eq!(
        binary.read("claude-home"),
        binary.root.path().join("home").to_string_lossy()
    );
}

#[test]
fn binary_commits_outside_the_workspace_with_a_cleared_environment() {
    let binary = Binary::run();
    let bytes =
        std::fs::read(binary.root.path().join("api/outputs/result.bundle")).expect("result.bundle");
    binary.source.accept(&bytes);

    let repo = binary.root.path().join("work/repo").display().to_string();
    let log = binary.read("git.log");
    let mut commits = 0;
    for call in log.split("\nEND\n").filter(|call| !call.is_empty()) {
        let mut lines = call.lines();
        let args = lines.next().expect("arguments");
        let words: Vec<&str> = args.split_whitespace().collect();
        let builds = [
            "read-tree",
            "add",
            "write-tree",
            "commit-tree",
            "update-ref",
        ]
        .iter()
        .any(|command| words.contains(command));
        if !builds {
            continue;
        }
        commits += usize::from(words.contains(&"commit-tree"));
        assert!(words.contains(&"--git-dir"), "{args}");
        assert!(
            !args.contains(&format!("--git-dir {repo}"))
                && !args.contains(&format!("--git-dir={repo}"))
                && !args.contains(&format!("-C {repo}")),
            "git ran in the agent repository: {args}"
        );
        for line in lines {
            let name = line.split('=').next().expect("name");
            assert!(
                name.starts_with("GIT_") || ["PATH", "PWD", "SHLVL", "_", "OLDPWD"].contains(&name),
                "{name} reached: {args}"
            );
        }
    }
    assert_eq!(commits, 1, "{log}");
}

/// `count` ignored files of `len` bytes each, all reported as produced.
async fn produce(source: &Source, count: usize, len: usize) -> (Job, i32) {
    let files: Vec<Value> = (0..count)
        .map(|n| {
            file(
                &format!("f{n}.bin"),
                &format!("out/f{n}.bin"),
                "application/octet-stream",
            )
        })
        .collect();
    let job = Job::new(source, &source.envelope());
    let code = job
        .run(Value::Array(files), move |repo| {
            std::fs::write(repo.join(".gitignore"), "*.bin\n").expect("ignore");
            for n in 0..count {
                std::fs::write(repo.join(format!("out/f{n}.bin")), vec![0_u8; len])
                    .expect("a produced file");
            }
        })
        .await;
    (job, code)
}

#[tokio::test]
async fn too_many_produced_files_fail_the_result() {
    let source = Source::new();
    let (job, code) = produce(&source, 33, 1).await;
    job.assert_invalid_output(code, "33 files");
    assert!(job.upload("agent-result.json").is_none());
}

#[tokio::test]
async fn produced_files_over_total_fail_the_result() {
    let source = Source::new();
    // Each file is at the limit of one file, all of them are above the limit together.
    let (job, code) = produce(&source, 7, 10 * 1024 * 1024).await;
    job.assert_invalid_output(code, "70 MiB");
    assert!(job.upload("agent-result.json").is_none());
}
