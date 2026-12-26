//! What the fake server knows: repositories, tokens, pull requests, runs and injected faults.

use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    path::{Path, PathBuf},
    process::Command,
    sync::{Mutex, MutexGuard, PoisonError},
};

use chrono::{DateTime, TimeDelta, Utc};
use olympus_domain::clock::SharedClock;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{Dispatch, Endpoint, FakeCall};
use crate::executable::write_executable;

pub(super) const APP_ID: &str = "12345";
pub(super) const INSTALLATION_ID: &str = "678";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Fault {
    Status(u16),
    RateLimit,
    Hang,
}

pub(super) struct Grant {
    pub repository: String,
    pub permissions: BTreeMap<String, String>,
    pub expires_at: DateTime<Utc>,
}

#[derive(Clone)]
pub(super) struct PullRequest {
    pub repository: String,
    pub number: i32,
    pub head: String,
    pub base: String,
    pub title: String,
    pub body: String,
    pub tip: String,
    pub merged_at: Option<DateTime<Utc>>,
    /// The squash commit on `main`.
    pub merge_commit_sha: Option<String>,
    /// Closed without a merge.
    pub closed_at: Option<DateTime<Utc>>,
    pub updated_at: DateTime<Utc>,
}

/// `(status, conclusion)` of each check run.
type CheckRuns = Vec<(String, Option<String>)>;

#[derive(Default)]
pub(super) struct Inner {
    pub keys: Vec<String>,
    pub tokens: HashMap<String, Grant>,
    pub calls: Vec<FakeCall>,
    pub app_jwts: Vec<String>,
    pub token_requests: Vec<Value>,
    pub issued_tokens: Vec<String>,
    pub pulls: Vec<PullRequest>,
    pub check_runs: HashMap<(String, String), CheckRuns>,
    pub reviews: HashMap<(String, i32), Vec<(String, String)>>,
    pub dispatches: Vec<(String, Dispatch)>,
    /// Runs that no dispatch created.
    pub added_runs: Vec<(String, Dispatch)>,
    /// When each workflow run was created.
    pub run_times: HashMap<u64, DateTime<Utc>>,
    pub run_listings: Vec<String>,
    /// The conclusion of each completed workflow run.
    pub conclusions: HashMap<(String, u64), String>,
    pub faults: HashMap<Endpoint, VecDeque<Fault>>,
    pub lost: HashMap<Endpoint, u32>,
    pub widen_next: bool,
    pub legacy_dispatch: bool,
}

impl Inner {
    pub fn fault(&mut self, endpoint: Endpoint) -> Option<Fault> {
        self.faults.get_mut(&endpoint).and_then(VecDeque::pop_front)
    }

    pub fn next_run_id(&self) -> u64 {
        let runs = self.dispatches.len() + self.added_runs.len();
        1001 + u64::try_from(runs).expect("few runs")
    }

    /// Whether the answer of this request has to break.
    pub fn loses(&mut self, endpoint: Endpoint) -> bool {
        match self.lost.get_mut(&endpoint) {
            Some(left) if *left > 0 => {
                *left -= 1;
                true
            }
            _ => false,
        }
    }

    pub fn record(&mut self, endpoint: Endpoint, repository: &str, status: u16, body: Value) {
        self.calls.push(FakeCall {
            endpoint,
            repository: repository.to_owned(),
            status,
            body,
        });
    }
}

pub(super) struct Shared {
    pub clock: SharedClock,
    pub root: PathBuf,
    pub repositories: Vec<String>,
    pub base_url: String,
    inner: Mutex<Inner>,
}

impl Shared {
    pub fn new(
        clock: SharedClock,
        root: PathBuf,
        repositories: Vec<String>,
        base_url: String,
        keys: Vec<String>,
    ) -> Self {
        Self {
            clock,
            root,
            repositories,
            base_url,
            inner: Mutex::new(Inner {
                keys,
                ..Inner::default()
            }),
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn repo_dir(&self, repository: &str) -> PathBuf {
        self.root.join(format!("{repository}.git"))
    }

    pub fn has_repository(&self, repository: &str) -> bool {
        self.repositories.iter().any(|known| known == repository)
    }

    pub fn tip(&self, repository: &str, branch: &str) -> Option<String> {
        rev_parse(&self.repo_dir(repository), &format!("refs/heads/{branch}"))
    }

    /// Issues `ghs_` and 40 letters or digits, valid for one hour.
    pub fn issue(&self, repository: &str, permissions: BTreeMap<String, String>) -> String {
        let digest = Sha256::digest(uuid::Uuid::now_v7().as_bytes());
        let token = format!("ghs_{}", &hex::encode(digest)[..40]);
        let expires_at = self.clock.now() + TimeDelta::hours(1);
        let mut inner = self.lock();
        inner.tokens.insert(
            token.clone(),
            Grant {
                repository: repository.to_owned(),
                permissions,
                expires_at,
            },
        );
        inner.issued_tokens.push(token.clone());
        token
    }

    /// The status that refuses `token` for this repository and permission, if any.
    pub fn refusal(
        &self,
        token: Option<&str>,
        repository: &str,
        permission: (&str, &str),
    ) -> Option<u16> {
        let now = self.clock.now();
        let inner = self.lock();
        let Some(grant) = token.and_then(|token| inner.tokens.get(token)) else {
            return Some(401);
        };
        if grant.expires_at <= now {
            return Some(401);
        }
        if grant.repository != repository {
            return Some(404);
        }
        let held = grant.permissions.get(permission.0).map(String::as_str);
        let enough = held == Some("write") || held == Some(permission.1);
        (!enough).then_some(403)
    }

    /// The head of a pull request follows its branch.
    pub fn refresh(&self, repository: &str) {
        let now = self.clock.now();
        let heads: Vec<(i32, String)> = self
            .lock()
            .pulls
            .iter()
            .filter(|pull| pull.repository == repository)
            .map(|pull| (pull.number, pull.head.clone()))
            .collect();
        for (number, head) in heads {
            let Some(tip) = self.tip(repository, &head) else {
                continue;
            };
            let mut inner = self.lock();
            let moved = inner.pulls.iter_mut().find(|pull| {
                pull.repository == repository && pull.number == number && pull.tip != tip
            });
            if let Some(pull) = moved {
                pull.tip = tip;
                pull.updated_at = now;
            }
        }
    }

    pub fn pull_json(&self, pull: &PullRequest) -> Value {
        let state = if pull.merged_at.is_some() || pull.closed_at.is_some() {
            "closed"
        } else {
            "open"
        };
        json!({
            "number": pull.number,
            "html_url": format!("{}/{}/pull/{}", self.base_url, pull.repository, pull.number),
            "head": {"ref": pull.head, "sha": pull.tip},
            "base": {"ref": pull.base},
            "title": pull.title,
            "body": pull.body,
            "state": state,
            "merged": pull.merged_at.is_some(),
            "merged_at": pull.merged_at,
            "merge_commit_sha": pull.merge_commit_sha,
            "updated_at": pull.updated_at,
        })
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // Best effort: a leftover temporary directory must not fail a test.
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// A `git` command without the host configuration.
pub(super) fn git_command() -> Command {
    let mut command = Command::new("git");
    command
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "Olympus Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@olympus.invalid")
        .env("GIT_COMMITTER_NAME", "Olympus Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@olympus.invalid");
    command
}

pub(super) fn rev_parse(git_dir: &Path, name: &str) -> Option<String> {
    let output = git_command()
        .arg("--git-dir")
        .arg(git_dir)
        .args(["rev-parse", "--verify", "--quiet"])
        .arg(format!("{name}^{{commit}}"))
        .output()
        .expect("run git");
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Refuses every ref outside `olympus/`, every non-fast-forward and every workflow change.
const UPDATE_HOOK: &str = r#"#!/bin/sh
ref="$1"
old="$2"
new="$3"
zero=0000000000000000000000000000000000000000
case "$ref" in
  refs/heads/olympus/*) ;;
  *) echo "the app may not write $ref" >&2; exit 1 ;;
esac
[ "$new" != "$zero" ] || { echo "deletion is refused" >&2; exit 1; }
if [ "$old" != "$zero" ]; then
  git merge-base --is-ancestor "$old" "$new" || { echo "not a fast-forward" >&2; exit 1; }
fi
git diff --quiet refs/heads/main "$new" -- .github/workflows || {
  echo "the app has no workflows permission" >&2
  exit 1
}
"#;

/// A bare repository with one commit of `files` on `main`.
pub(super) fn create_repository(dir: &Path, files: &[(&str, &str)]) {
    let work = dir.with_extension("seed");
    for (path, content) in files {
        let target = work.join(path);
        std::fs::create_dir_all(target.parent().expect("a file has a parent"))
            .expect("create a seed directory");
        std::fs::write(target, content).expect("write a seed file");
    }
    std::fs::create_dir_all(dir).expect("create a repository directory");
    run(git_command()
        .args(["init", "--quiet", "--bare", "--initial-branch=main"])
        .arg(dir));
    for args in [
        &["add", "--all", "--force"][..],
        &["commit", "--quiet", "--allow-empty", "--message", "seed"][..],
    ] {
        run(git_command()
            .arg("--git-dir")
            .arg(dir)
            .arg("--work-tree")
            .arg(&work)
            .args(args)
            .current_dir(&work));
    }
    std::fs::remove_dir_all(&work).expect("remove the seed directory");
    let hook = dir.join("hooks/update");
    std::fs::create_dir_all(dir.join("hooks")).expect("create the hook directory");
    write_executable(&hook, UPDATE_HOOK);
}

fn run(command: &mut Command) {
    let output = command.output().expect("run git");
    assert!(
        output.status.success(),
        "{command:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}
