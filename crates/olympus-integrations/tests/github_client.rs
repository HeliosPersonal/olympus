//! Acceptance tests of the GitHub App client and `git push` (AC-05, T5) against the fake GitHub
//! of `olympus-testkit`. No database and no network outside the loopback interface.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
    time::Duration,
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use olympus_app::tools::{
    BranchPush, GithubApi, GithubError, InstallationToken, NewPullRequest, PullRequestPatch,
    RemoteBranches,
};
use olympus_domain::{
    clock::SharedClock,
    tools::{OperationKind, Permissions, PrState, required_permissions},
};
use olympus_integrations::{
    github::{GitCliRemote, GithubApp, GithubEndpoints, HttpGithub, InvalidAppKey, TokenMinter},
    settings::SettingsError,
};
use olympus_testkit::{
    ManualClock,
    github::{Endpoint, FakeGithub, app_keys, basic_authorization},
};
use serde_json::{Value, json};
use tempfile::TempDir;

const WIDGETS: &str = "acme/widgets";
const OTHER: &str = "acme/other";
const BRANCH: &str = "olympus/fixture-1-00000001-developer";
const APP_ID: u64 = 12_345;
const INSTALLATION_ID: u64 = 678;

fn start_time() -> DateTime<Utc> {
    "2026-12-14T10:00:00Z".parse().expect("test instant")
}

struct World {
    github: FakeGithub,
    clock: Arc<ManualClock>,
    scratch: TempDir,
}

/// Runs `git` without the host configuration.
fn git_output(args: &[&str]) -> std::process::Output {
    Command::new("git")
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_AUTHOR_NAME", "Olympus Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@olympus.invalid")
        .env("GIT_COMMITTER_NAME", "Olympus Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@olympus.invalid")
        .stdin(Stdio::null())
        .output()
        .expect("run git")
}

fn git(args: &[&str]) -> String {
    let output = git_output(args);
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn text(path: &Path) -> &str {
    path.to_str().expect("a UTF-8 path")
}

impl World {
    async fn new() -> Self {
        let clock = Arc::new(ManualClock::new(start_time()));
        let github = FakeGithub::start(
            clock.clone(),
            &[WIDGETS, OTHER],
            &[("src/lib.rs", "pub fn answer() -> u32 { 42 }\n")],
        )
        .await;
        Self {
            github,
            clock,
            scratch: TempDir::new().expect("scratch directory"),
        }
    }

    fn shared_clock(&self) -> SharedClock {
        self.clock.clone()
    }

    fn endpoints(&self) -> GithubEndpoints {
        GithubEndpoints {
            api_url: self.github.api_url(),
            git_url: self.github.git_url(),
        }
    }

    fn minter(&self, key: usize) -> TokenMinter {
        let app = GithubApp {
            app_id: APP_ID,
            installation_id: INSTALLATION_ID,
            repositories: vec![WIDGETS.to_owned(), OTHER.to_owned()],
        };
        TokenMinter::new(app, &app_keys()[key].private_pem, self.shared_clock())
            .expect("a valid app key")
    }

    fn client_with_key(&self, key: usize) -> HttpGithub {
        HttpGithub::new(self.endpoints(), self.minter(key)).expect("a client")
    }

    fn client(&self) -> HttpGithub {
        self.client_with_key(0)
    }

    fn remote(&self) -> GitCliRemote {
        GitCliRemote::new(self.endpoints())
    }

    async fn token(&self, permissions: &Permissions) -> InstallationToken {
        self.client()
            .installation_token(WIDGETS, permissions)
            .await
            .expect("an installation token")
    }

    /// A token that may do everything that any operation does.
    async fn wide_token(&self) -> InstallationToken {
        self.token(&Permissions::from([
            ("actions", "write"),
            ("checks", "read"),
            ("contents", "write"),
            ("pull_requests", "write"),
        ]))
        .await
    }

    /// A bare copy of the repository, as the mirror of Olympus holds it.
    fn mirror(&self) -> PathBuf {
        let mirror = self.scratch.path().join("mirror.git");
        if !mirror.exists() {
            git(&[
                "clone",
                "--quiet",
                "--bare",
                text(&self.github.repo_dir(WIDGETS)),
                text(&mirror),
            ]);
        }
        mirror
    }

    fn main_sha(&self) -> String {
        self.github
            .branch_tip(WIDGETS, "main")
            .expect("main exists")
    }

    /// A commit on top of `parent` that only the mirror has.
    fn commit(&self, parent: &str, message: &str) -> String {
        let mirror = self.mirror();
        let dir = text(&mirror);
        let tree = git(&["--git-dir", dir, "rev-parse", &format!("{parent}^{{tree}}")]);
        git(&[
            "--git-dir",
            dir,
            "commit-tree",
            &tree,
            "-p",
            parent,
            "-m",
            message,
        ])
    }

    async fn push(&self, branch: &str, sha: &str) -> Result<(), GithubError> {
        let token = self.wide_token().await;
        let mirror = self.mirror();
        let push = BranchPush {
            mirror_dir: &mirror,
            branch,
            head_sha: sha,
        };
        self.remote().push(&token, &push).await
    }

    /// `git push` as anybody with the token could run it.
    fn plain_push(&self, token: &str, sha: &str, branch: &str) -> std::process::Output {
        let mirror = self.mirror();
        let header = format!(
            "http.extraHeader=Authorization: {}",
            basic_authorization(token)
        );
        let url = format!("{}/{WIDGETS}.git", self.github.git_url());
        git_output(&[
            "--git-dir",
            text(&mirror),
            "-c",
            "credential.helper=",
            "-c",
            "http.proxy=",
            "-c",
            &header,
            "push",
            "--porcelain",
            &url,
            &format!("{sha}:refs/heads/{branch}"),
        ])
    }

    fn calls_to(&self, endpoint: Endpoint) -> usize {
        let calls = self.github.calls();
        calls.iter().filter(|c| c.endpoint == endpoint).count()
    }
}

/// The claims of the App JWT.
fn claims(jwt: &str) -> (Value, Value) {
    let mut parts = jwt.split('.').map(|part| {
        let bytes = URL_SAFE_NO_PAD.decode(part).expect("base64url");
        serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null)
    });
    let header = parts.next().expect("a header");
    (header, parts.next().expect("claims"))
}

/// A request with the token, sent without the client under test.
async fn raw_get(world: &World, path: &str, token: &str) -> u16 {
    reqwest::Client::builder()
        .no_proxy()
        .build()
        .expect("a client")
        .get(format!("{}{path}", world.github.api_url()))
        .header("accept", "application/vnd.github+json")
        .header("x-github-api-version", "2022-11-28")
        .header("user-agent", "olympus")
        .bearer_auth(token)
        .send()
        .await
        .expect("a response")
        .status()
        .as_u16()
}

#[tokio::test]
async fn requests_are_exact() {
    let world = World::new().await;
    let client = world.client();
    let token = world.wide_token().await;
    assert_eq!(token.repository(), WIDGETS);
    assert_eq!(world.github.issued_tokens(), [token.value()]);

    let main = world.main_sha();
    let head = world.commit(&main, "work");
    world.push(BRANCH, &head).await.expect("push");
    assert_eq!(
        world.github.branch_tip(WIDGETS, BRANCH).as_deref(),
        Some(head.as_str())
    );

    assert_eq!(
        client.branch_head(&token, BRANCH).await,
        Ok(Some(head.clone()))
    );
    assert_eq!(client.branch_head(&token, "olympus/absent").await, Ok(None));
    let new = NewPullRequest {
        head: BRANCH,
        base: "main",
        title: "Add the widget",
        body: "It works.",
    };
    let created = client
        .create_pull_request(&token, &new)
        .await
        .expect("create");
    assert_eq!(created.number, 7);
    assert_eq!(created.head_ref, BRANCH);
    assert_eq!(created.head_sha, head);
    assert_eq!(created.base_ref, "main");
    assert_eq!(created.title, "Add the widget");
    assert_eq!(created.body, "It works.");
    assert_eq!(created.state, PrState::Open);
    assert_eq!(created.updated_at, start_time());
    let url = world.github.pull_requests(WIDGETS)[0]["html_url"].clone();
    assert_eq!(json!(created.url), url);

    let patch = PullRequestPatch {
        title: Some("Add two widgets"),
        body: None,
    };
    let updated = client
        .update_pull_request(&token, 7, &patch)
        .await
        .expect("update");
    assert_eq!(updated.title, "Add two widgets");
    assert_eq!(updated.body, "It works.");
    let patch = PullRequestPatch {
        title: None,
        body: Some("Both work."),
    };
    client
        .update_pull_request(&token, 7, &patch)
        .await
        .expect("update the body");
    let read = client.pull_request(&token, 7).await.expect("read");
    assert_eq!(
        (read.title.as_str(), read.body.as_str()),
        ("Add two widgets", "Both work.")
    );
    let found = client
        .find_pull_request(&token, BRANCH)
        .await
        .expect("find");
    assert_eq!(found.map(|pull| pull.number), Some(7));
    assert_eq!(
        client.find_pull_request(&token, "olympus/absent").await,
        Ok(None)
    );

    world.github.set_check_runs(
        WIDGETS,
        &head,
        &[("completed", Some("success")), ("queued", None)],
    );
    let checks = client.check_runs(&token, &head).await.expect("check runs");
    let checks: Vec<(&str, Option<&str>)> = checks
        .iter()
        .map(|c| (c.status.as_str(), c.conclusion.as_deref()))
        .collect();
    assert_eq!(checks, [("completed", Some("success")), ("queued", None)]);
    world.github.add_review(WIDGETS, 7, "lead", "APPROVED");
    let reviews = client.reviews(&token, 7).await.expect("reviews");
    assert_eq!(
        reviews
            .iter()
            .map(|r| (r.user.as_str(), r.state.as_str()))
            .collect::<Vec<_>>(),
        [("lead", "APPROVED")]
    );
    world.github.merge(WIDGETS, 7);
    let merged = client.pull_request(&token, 7).await.expect("read merged");
    assert_eq!(merged.state, PrState::Merged);

    let inputs = BTreeMap::from([("olympus_operation_key".to_owned(), "k-1".to_owned())]);
    let run = client
        .dispatch_workflow(&token, "ci.yml", BRANCH, &inputs)
        .await
        .expect("dispatch")
        .expect("a run id");
    let runs = client.workflow_runs(&token, &head).await.expect("runs");
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].run_id, run);
    assert_eq!(runs[0].display_title, "olympus k-1");
    assert_eq!(runs[0].head_sha, head);
    assert_eq!(runs[0].status, "queued");
    world.github.legacy_dispatch();
    assert_eq!(
        client
            .dispatch_workflow(&token, "ci.yml", BRANCH, &inputs)
            .await,
        Ok(None)
    );

    let permissions = json!({"actions": "write", "checks": "read", "contents": "write",
                             "pull_requests": "write"});
    let token_body = json!({"repositories": ["widgets"], "permissions": permissions});
    let expected = [
        (Endpoint::Token, token_body.clone()),
        (Endpoint::Token, token_body),
        (Endpoint::Push, Value::Null),
        (Endpoint::BranchHead, Value::Null),
        (Endpoint::BranchHead, Value::Null),
        (
            Endpoint::PrCreate,
            json!({"head": BRANCH, "base": "main", "title": "Add the widget", "body": "It works."}),
        ),
        (Endpoint::PrUpdate, json!({"title": "Add two widgets"})),
        (Endpoint::PrUpdate, json!({"body": "Both work."})),
        (Endpoint::PrRead, Value::Null),
        (Endpoint::PrFind, Value::Null),
        (Endpoint::PrFind, Value::Null),
        (Endpoint::CheckRuns, Value::Null),
        (Endpoint::Reviews, Value::Null),
        (Endpoint::PrRead, Value::Null),
        (
            Endpoint::Dispatch,
            json!({"ref": BRANCH, "inputs": {"olympus_operation_key": "k-1"},
                   "return_run_details": true}),
        ),
        (Endpoint::Runs, Value::Null),
        (
            Endpoint::Dispatch,
            json!({"ref": BRANCH, "inputs": {"olympus_operation_key": "k-1"},
                   "return_run_details": true}),
        ),
    ];
    let calls = world.github.calls();
    let actual: Vec<(Endpoint, Value)> = calls
        .iter()
        .map(|call| {
            assert_eq!(call.repository, WIDGETS, "{:?}", call.endpoint);
            (call.endpoint, call.body.clone())
        })
        .collect();
    assert_eq!(actual, expected);

    let now = start_time().timestamp();
    let jwts = world.github.app_jwts();
    assert_eq!(jwts.len(), 2);
    for jwt in jwts {
        let (header, claims) = claims(&jwt);
        assert_eq!(header["alg"], "RS256");
        assert_eq!(claims["iss"], json!(APP_ID.to_string()));
        assert_eq!(claims["iat"], json!(now - 60));
        assert_eq!(claims["exp"], json!(now + 540));
    }
}

#[tokio::test]
async fn token_scope_is_enforced() {
    let world = World::new().await;
    let client = world.client();
    let permissions = required_permissions(OperationKind::PrOpen);

    for repository in ["acme/third", "other/widgets", "widgets", ""] {
        let refused = client.installation_token(repository, &permissions).await;
        assert!(
            matches!(refused, Err(GithubError::RepositoryNotAllowed)),
            "{repository:?}: {refused:?}"
        );
    }
    assert!(world.github.calls().is_empty());
    assert!(world.github.token_requests().is_empty());

    // The token names its repository, so GitHub refuses it elsewhere.
    let token = world
        .token(&required_permissions(OperationKind::GitPush))
        .await;
    let own = format!("/repos/{WIDGETS}/git/ref/heads/main");
    let other = format!("/repos/{OTHER}/git/ref/heads/main");
    assert_eq!(raw_get(&world, &own, token.value()).await, 200);
    assert_eq!(raw_get(&world, &other, token.value()).await, 404);

    world.github.widen_next_token();
    let widened = client.installation_token(WIDGETS, &permissions).await;
    assert!(
        matches!(widened, Err(GithubError::TokenTooBroad)),
        "{widened:?}"
    );
    assert!(
        client
            .installation_token(WIDGETS, &permissions)
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn push_outside_olympus_is_refused() {
    let world = World::new().await;
    let client = world.client();
    let main = world.main_sha();
    let head = world.commit(&main, "work");

    let token = world.wide_token().await;
    let before = world.github.calls().len();
    let mirror = world.mirror();
    for branch in ["main", "feature/x", "olympus", "refs/heads/olympus/x"] {
        let push = BranchPush {
            mirror_dir: &mirror,
            branch,
            head_sha: &head,
        };
        assert_eq!(
            world.remote().push(&token, &push).await,
            Err(GithubError::InvalidTarget),
            "{branch}"
        );
    }
    let new = NewPullRequest {
        head: "feature/x",
        base: "main",
        title: "t",
        body: "b",
    };
    assert_eq!(
        client.create_pull_request(&token, &new).await,
        Err(GithubError::InvalidTarget)
    );
    assert_eq!(
        client
            .dispatch_workflow(&token, "ci.yml", "main", &BTreeMap::new())
            .await,
        Err(GithubError::InvalidTarget)
    );
    assert_eq!(world.github.calls().len(), before);

    // GitHub refuses it too, whatever client sends it.
    let output = world.plain_push(token.value(), &head, "main");
    assert!(!output.status.success());
    assert_eq!(world.main_sha(), main);

    let sibling = world.commit(&main, "other work");
    world.push(BRANCH, &head).await.expect("the first push");
    assert_eq!(
        world.push(BRANCH, &sibling).await,
        Err(GithubError::Validation),
        "a push is never forced"
    );
    assert_eq!(
        world.github.branch_tip(WIDGETS, BRANCH).as_deref(),
        Some(head.as_str())
    );
    // The same head again changes nothing and succeeds.
    let pushes = world.calls_to(Endpoint::Push);
    world.push(BRANCH, &head).await.expect("nothing to do");
    assert_eq!(world.calls_to(Endpoint::Push), pushes);
}

fn assert_no_leak(error: GithubError, token: &str) {
    let shown = format!("{error} {error:?}");
    assert!(!shown.contains(token), "{shown}");
    assert!(
        !shown.contains("provider-text-that-must-not-leak"),
        "{shown}"
    );
}

#[tokio::test]
async fn provider_errors_are_typed() {
    use GithubError as E;
    let table = [
        (E::Unauthorized, "unauthorized", true),
        (E::Forbidden, "forbidden", true),
        (E::NotFound, "not_found", true),
        (E::Validation, "validation", true),
        (E::Rejected(409), "rejected", true),
        (E::RateLimited, "rate_limited", false),
        (E::Server(500), "server", false),
        (E::Timeout, "timeout", false),
        (E::Transport, "transport", false),
        (E::Unreadable, "unreadable", false),
        (E::RepositoryNotAllowed, "repository_not_allowed", true),
        (E::TokenTooBroad, "token_too_broad", true),
        (E::InvalidTarget, "invalid_target", true),
        (E::SigningFailed, "signing_failed", true),
    ];
    for (error, label, definite) in table {
        assert_eq!(error.label(), label);
        assert_eq!(error.is_definite(), definite, "{label}");
    }

    let world = World::new().await;
    let client = world.client();
    let main = world.main_sha();
    let head = world.commit(&main, "work");
    let token = world.wide_token().await;
    world.push(BRANCH, &head).await.expect("push");
    let new = NewPullRequest {
        head: BRANCH,
        base: "main",
        title: "t",
        body: "b",
    };
    client
        .create_pull_request(&token, &new)
        .await
        .expect("create");

    let statuses = [
        (301, E::Rejected(301)),
        (401, E::Unauthorized),
        (403, E::Forbidden),
        (404, E::NotFound),
        (409, E::Rejected(409)),
        (422, E::Validation),
        (429, E::RateLimited),
        (500, E::Server(500)),
    ];
    for (status, expected) in statuses {
        let before = world.github.calls().len();
        world.github.fail_next(Endpoint::PrRead, status);
        let error = client
            .pull_request(&token, 7)
            .await
            .expect_err("an injected failure");
        assert_eq!(error, expected, "{status}");
        assert_eq!(
            world.github.calls().len(),
            before + 1,
            "{status}: one request"
        );
        assert_no_leak(error, token.value());
    }
    world.github.rate_limit_next(Endpoint::PrRead);
    assert_eq!(client.pull_request(&token, 7).await, Err(E::RateLimited));
    world.github.lose_response(Endpoint::PrRead, 1);
    assert_eq!(client.pull_request(&token, 7).await, Err(E::Transport));
    let quick = world.client().with_timeout(Duration::from_millis(200));
    world.github.hang_next(Endpoint::PrRead);
    assert_eq!(quick.pull_request(&token, 7).await, Err(E::Timeout));
    assert!(client.pull_request(&token, 7).await.is_ok());

    // The same errors when the token itself is refused.
    world.github.fail_next(Endpoint::Token, 500);
    let permissions = required_permissions(OperationKind::GitPush);
    let refused = client.installation_token(WIDGETS, &permissions).await;
    assert!(matches!(refused, Err(E::Server(500))), "{refused:?}");

    let mirror = world.mirror();
    let next = world.commit(&head, "more work");
    let push = BranchPush {
        mirror_dir: &mirror,
        branch: BRANCH,
        head_sha: &next,
    };
    let remote = world.remote();
    for (status, expected) in [
        (401, E::Unauthorized),
        (403, E::Forbidden),
        (404, E::NotFound),
        (500, E::Transport),
    ] {
        world.github.fail_next(Endpoint::Push, status);
        let error = remote
            .push(&token, &push)
            .await
            .expect_err("an injected failure");
        assert_eq!(error, expected, "push {status}");
        assert_no_leak(error, token.value());
    }
    let quick = world.remote().with_timeout(Duration::from_millis(500));
    world.github.hang_next(Endpoint::Push);
    assert_eq!(quick.push(&token, &push).await, Err(E::Timeout));
    assert_eq!(
        world.github.branch_tip(WIDGETS, BRANCH).as_deref(),
        Some(head.as_str())
    );
    world.github.lose_response(Endpoint::Push, 1);
    assert_eq!(remote.push(&token, &push).await, Err(E::Transport));
    assert_eq!(
        world.github.branch_tip(WIDGETS, BRANCH).as_deref(),
        Some(next.as_str()),
        "the push was applied"
    );

    // Nothing listens on the port.
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        listener.local_addr().expect("address").port()
    };
    let closed = GithubEndpoints {
        api_url: format!("http://127.0.0.1:{port}"),
        git_url: format!("http://127.0.0.1:{port}/git"),
    };
    let client = HttpGithub::new(closed.clone(), world.minter(0)).expect("a client");
    let refused = client.installation_token(WIDGETS, &permissions).await;
    assert!(matches!(refused, Err(E::Transport)), "{refused:?}");
    assert_eq!(
        GitCliRemote::new(closed).push(&token, &push).await,
        Err(E::Transport)
    );
}

fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read a source directory") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
}

#[tokio::test]
async fn private_key_is_read_in_one_place() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&crates).expect("read the crates") {
        let src = entry.expect("a crate").path().join("src");
        if src.is_dir() {
            sources(&src, &mut files);
        }
    }
    let mut naming: Vec<String> = files
        .iter()
        .filter(|file| {
            std::fs::read_to_string(file)
                .expect("read a source file")
                .contains("OLYMPUS_GITHUB_APP_PRIVATE_KEY")
        })
        .map(|file| {
            file.strip_prefix(&crates)
                .expect("under the crates")
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    naming.sort();
    // The settings catalogue lists the name for its presence check; only the minter reads the key.
    assert_eq!(
        naming,
        [
            "olympus-integrations/src/github/minter.rs",
            "olympus-platform/src/runtime_settings.rs",
        ]
    );

    let world = World::new().await;
    let minter = world.minter(0);
    assert_eq!(format!("{minter:?}"), "TokenMinter(..)");
    let token = InstallationToken::new("fake-token-value".to_owned(), WIDGETS.to_owned());
    assert_eq!(token.value(), "fake-token-value");
    assert_eq!(format!("{token:?}"), "InstallationToken(..)");
}

#[tokio::test]
async fn app_key_rotation_drill() {
    let world = World::new().await;
    let [first, second] = app_keys();
    let old = world.client_with_key(0);
    let new = world.client_with_key(1);
    let permissions = required_permissions(OperationKind::GitPush);
    let works = |client: HttpGithub| {
        let permissions = permissions.clone();
        async move {
            let result = client.installation_token(WIDGETS, &permissions).await;
            (client, result.map(drop))
        }
    };

    let (old, result) = works(old).await;
    assert_eq!(result, Ok(()));
    let (new, result) = works(new).await;
    assert_eq!(result, Err(GithubError::Unauthorized));

    world.github.accept_keys(&[first, second]);
    let (old, result) = works(old).await;
    assert_eq!(result, Ok(()));
    let (new, result) = works(new).await;
    assert_eq!(result, Ok(()));

    world.github.accept_keys(&[second]);
    let (_, result) = works(old).await;
    assert_eq!(result, Err(GithubError::Unauthorized));
    let (_, result) = works(new).await;
    assert_eq!(result, Ok(()));
}

#[test]
fn github_settings_rules() {
    const APP: &str = "OLYMPUS_GITHUB_APP_ID";
    const INSTALLATION: &str = "OLYMPUS_GITHUB_APP_INSTALLATION_ID";
    const KEY: &str = "OLYMPUS_GITHUB_APP_PRIVATE_KEY";
    const REPOSITORIES: &str = "OLYMPUS_GITHUB_REPOSITORIES";
    const API: &str = "OLYMPUS_GITHUB_API_URL";
    const GIT: &str = "OLYMPUS_GITHUB_GIT_URL";
    let clock: SharedClock = Arc::new(ManualClock::new(start_time()));
    let valid = BTreeMap::from([
        (APP, "12345".to_owned()),
        (INSTALLATION, "678".to_owned()),
        (KEY, app_keys()[0].private_pem.clone()),
        (REPOSITORIES, "acme/widgets,acme/other".to_owned()),
    ]);
    let minter = |values: &BTreeMap<&str, String>| {
        TokenMinter::from_lookup(&|name| values.get(name).cloned(), clock.clone()).map(drop)
    };
    assert_eq!(minter(&valid), Ok(()));

    for name in [APP, INSTALLATION, KEY, REPOSITORIES] {
        let mut values = valid.clone();
        values.remove(name);
        assert_eq!(minter(&values), Err(SettingsError::Missing(name)));
    }
    let many = |count: usize| {
        (0..count)
            .map(|n| format!("acme/r{n}"))
            .collect::<Vec<_>>()
            .join(",")
    };
    let invalid = [
        (APP, "0".to_owned()),
        (APP, "v1".to_owned()),
        (INSTALLATION, "0".to_owned()),
        (INSTALLATION, "-1".to_owned()),
        (REPOSITORIES, String::new()),
        (REPOSITORIES, "widgets".to_owned()),
        (REPOSITORIES, "acme/widgets:v1".to_owned()),
        (REPOSITORIES, "acme/widgets,acme".to_owned()),
        (REPOSITORIES, many(101)),
        (KEY, "not a key".to_owned()),
    ];
    for (name, value) in invalid {
        let mut values = valid.clone();
        values.insert(name, value.clone());
        assert_eq!(
            minter(&values),
            Err(SettingsError::Invalid(name)),
            "{name}={value}"
        );
    }
    let mut values = valid.clone();
    values.insert(REPOSITORIES, many(100));
    assert_eq!(minter(&values), Ok(()));

    let app = GithubApp {
        app_id: APP_ID,
        installation_id: INSTALLATION_ID,
        repositories: vec![WIDGETS.to_owned()],
    };
    assert!(matches!(
        TokenMinter::new(app, "not a key", clock.clone()),
        Err(InvalidAppKey)
    ));

    let endpoints = |values: &[(&str, &str)]| {
        GithubEndpoints::from_lookup(&|name| {
            values
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
        })
        .map(|found| (found.api_url, found.git_url))
    };
    assert_eq!(
        endpoints(&[]),
        Ok((
            "https://api.github.com".to_owned(),
            "https://github.com".to_owned()
        ))
    );
    assert_eq!(
        endpoints(&[
            (API, "https://github.example.com/api/v3/"),
            (GIT, "https://github.example.com/")
        ]),
        Ok((
            "https://github.example.com/api/v3".to_owned(),
            "https://github.example.com".to_owned()
        ))
    );
    for name in [API, GIT] {
        for value in [
            "http://github.example.com",
            "https://user@github.example.com",
            "https://user:pass@github.example.com",
            "https://github.example.com/?a=1",
            "https://github.example.com/#x",
            "https://",
            "github.example.com",
        ] {
            assert_eq!(
                endpoints(&[(name, value)]),
                Err(SettingsError::Invalid(name)),
                "{name}={value}"
            );
        }
    }
}
