//! Acceptance tests for the security clarifications of the agent Job (AC-03, T3): the agent's
//! tree is untrusted, and so is what it asks the runner to publish.

// reason: test code may read the environment and the wall clock
#![allow(clippy::disallowed_methods)]

use std::{
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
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
    redact::{Redactor, SecretRegistry, Surface},
    workflow::step_result::ArtifactRef,
};
use olympus_integrations::agent::{
    ClaudeCodeClient, CommandOutput, CommandRunner, CommandSpec, FsWorkspaceFiles, GitJobWorkspace,
};
use olympus_runner::{EntrypointSettings, JobPorts, run_job};
use olympus_testkit::git::{GitDir, temp_git_repo};
use serde_json::{Value, json};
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
            credentials_dir: dir("mounted"),
            home: dir("home"),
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

fn script(path: &Path, text: &str) {
    std::fs::write(path, text).expect("script");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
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
        script(
            &repo.join(".git/hooks").join(name),
            &format!("#!/bin/sh\n'{hook}' < /dev/null\n"),
        );
    }
}

/// A script that records that it ran, with a variable of the host.
fn marker_hook(dir: &Path) -> (PathBuf, PathBuf) {
    let marker = dir.join("marker");
    let hook = dir.join("hook.sh");
    script(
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

fn assert_installed(path: &Path, content: &str) {
    let meta = std::fs::symlink_metadata(path).expect("installed");
    assert!(meta.is_file(), "a regular file, not a link");
    assert_eq!(meta.permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::read_to_string(path).expect("read"), content);
}

#[tokio::test]
async fn mounted_auth_files_are_copied_and_never_written_through_links() {
    let source = Source::new();
    let secret = "mounted-value-0123456789";
    let content = json!({"accessToken": secret}).to_string();
    for existing in ["nothing", "link", "open file"] {
        let job = Job::new(&source, &source.envelope());
        // The layout of a Kubernetes secret mount.
        let mounted = &job.settings.credentials_dir;
        std::fs::create_dir(mounted.join("..2026")).expect("data dir");
        std::fs::write(mounted.join("..2026/token.json"), &content).expect("value");
        symlink("..2026", mounted.join("..data")).expect("data link");
        symlink("..data/token.json", mounted.join("token.json")).expect("file link");

        let installed = job.settings.home.join(".claude/token.json");
        let victim = job.root.path().join("victim");
        std::fs::write(&victim, "untouched").expect("victim");
        std::fs::create_dir_all(job.settings.home.join(".claude")).expect("dir");
        match existing {
            "link" => symlink(&victim, &installed).expect("planted link"),
            "open file" => {
                std::fs::write(&installed, "old").expect("old");
                std::fs::set_permissions(&installed, std::fs::Permissions::from_mode(0o644))
                    .expect("chmod");
            }
            _ => {}
        }

        assert_eq!(job.run(json!([]), |_| {}).await, 0, "{existing}");
        assert_installed(&installed, &content);
        assert_eq!(
            std::fs::read_to_string(&victim).expect("victim"),
            "untouched",
            "{existing}"
        );
        let redactor = Redactor {
            registry: job.registry.clone(),
        };
        assert!(
            !redactor
                .redact(Surface::Transcript, secret)
                .contains(secret)
        );
    }
}

/// The built binary with a fake `claude` and a logging `git` first on its `PATH`.
struct Binary {
    root: TempDir,
    source: Source,
}

impl Binary {
    fn run() -> Self {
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
        script(
            &path("bin/git"),
            &format!(
                "#!/bin/sh\n{{ echo \"ARGS $*\" | tr '\\n' ' '; echo; env; echo END; }} >> '{log}/git.log'\n\
                 exec '{}' \"$@\"\n",
                real_git.display()
            ),
        );
        script(
            &path("bin/claude"),
            &format!(
                "#!/bin/sh\n\
                 if [ \"$1\" = --version ]; then echo '2.1.355 (Claude Code)'; exit 0; fi\n\
                 printf '%s' \"$HOME\" > '{log}/claude-home'\n\
                 cat > /dev/null\n\
                 echo agent > app.txt\n\
                 cat '{}'\n",
                fixtures().join("claude/success.jsonl").display()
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

        let output = Command::new(env!("CARGO_BIN_EXE_olympus-runner"))
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", path("bin").display()))
            .env("HOME", path("host-home"))
            .env("OLYMPUS_T3_CANARY", "host-only")
            .arg("run")
            .arg("--envelope")
            .arg(path("envelope.json"))
            .arg("--workdir")
            .arg(path("work"))
            .arg("--credentials")
            .arg(path("mounted"))
            .arg("--home")
            .arg(path("home"))
            .arg("--termination-log")
            .arg(path("termination-log"))
            .arg("--api-dir")
            .arg(path("api"))
            .output()
            .expect("run olympus-runner");
        assert_eq!(
            output.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        Self { root, source }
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
