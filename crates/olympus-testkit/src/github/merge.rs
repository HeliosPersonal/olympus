//! Merging a pull request: the request of the App, the merge of the owner and the changes a test
//! makes to a branch. A merge is a squash commit on `main`.

use std::{io::Write, path::Path, process::Stdio};

use axum::response::Response;
use serde_json::{Value, json};

use super::{
    Endpoint, FakeGithub,
    rest::{failure, reply},
    state::{Shared, git_command, rev_parse},
};

/// The status that refuses the token. A merge also needs `pull_requests: write`.
pub(super) fn refused(
    shared: &Shared,
    token: Option<&str>,
    repository: &str,
    endpoint: Endpoint,
    permission: (&str, &str),
) -> Option<u16> {
    shared.refusal(token, repository, permission).or_else(|| {
        (endpoint == Endpoint::PrMerge)
            .then(|| shared.refusal(token, repository, ("pull_requests", "write")))
            .flatten()
    })
}

/// The trimmed output of `git` in a bare repository, or `None` when it fails.
fn git(dir: &Path, index: Option<&Path>, args: &[&str], input: &[u8]) -> Option<String> {
    let mut command = git_command();
    command
        .arg("--git-dir")
        .arg(dir)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(index) = index {
        command.env("GIT_INDEX_FILE", index);
    }
    let mut child = command.spawn().expect("run git");
    let mut stdin = child.stdin.take().expect("stdin is piped");
    stdin.write_all(input).expect("write to git");
    drop(stdin);
    let output = child.wait_with_output().expect("git ends");
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Commits `tree` on top of the branch and moves the branch there.
fn advance(dir: &Path, branch: &str, tree: &str, message: &str) -> String {
    let parent = format!("refs/heads/{branch}");
    let commit = git(
        dir,
        None,
        &["commit-tree", tree, "-p", &parent, "-m", message],
        &[],
    )
    .expect("commit the tree");
    git(dir, None, &["update-ref", &parent, &commit], &[]).expect("move the branch");
    commit
}

/// Puts the changes of `head` on `main` as one commit. `None` when they conflict.
fn squash(dir: &Path, head: &str) -> Option<String> {
    let tree = git(
        dir,
        None,
        &["merge-tree", "--write-tree", "main", head],
        &[],
    )?;
    Some(advance(dir, "main", &tree, "squash"))
}

/// Squashes the pull request and marks it merged. `None` when it conflicts.
fn apply(shared: &Shared, repository: &str, number: i32) -> Option<String> {
    let head = shared
        .lock()
        .pulls
        .iter()
        .find(|pull| pull.repository == repository && pull.number == number)
        .map(|pull| pull.tip.clone())?;
    let commit = squash(&shared.repo_dir(repository), &head)?;
    let now = shared.clock.now();
    let mut inner = shared.lock();
    let pull = inner
        .pulls
        .iter_mut()
        .find(|pull| pull.repository == repository && pull.number == number)?;
    pull.merged_at = Some(now);
    pull.merge_commit_sha = Some(commit.clone());
    pull.updated_at = now;
    Some(commit)
}

/// `PUT /pulls/{number}/merge`: only `squash`, only an open pull request at the given head.
pub(super) fn merge_pull(
    shared: &Shared,
    repository: &str,
    number: Option<i32>,
    body: &Value,
) -> Response {
    let found = shared
        .lock()
        .pulls
        .iter()
        .find(|pull| pull.repository == repository && Some(pull.number) == number)
        .map(|pull| {
            let closed = pull.merged_at.is_some() || pull.closed_at.is_some();
            (pull.number, pull.tip.clone(), closed)
        });
    let Some((number, tip, closed)) = found else {
        return failure(404);
    };
    if closed {
        return failure(405);
    }
    if body["merge_method"] != "squash" {
        return failure(422);
    }
    if body["sha"] != tip.as_str() {
        return failure(409);
    }
    match apply(shared, repository, number) {
        Some(sha) => reply(200, &json!({"sha": sha, "merged": true})),
        None => failure(405),
    }
}

/// `GET /git/commits/{sha}`.
pub(super) fn commit_read(shared: &Shared, repository: &str, sha: &str) -> Response {
    let dir = shared.repo_dir(repository);
    let tree = rev_parse(&dir, sha)
        .and_then(|_| git(&dir, None, &["rev-parse", &format!("{sha}^{{tree}}")], &[]));
    match tree {
        Some(tree) => reply(200, &json!({"sha": sha, "tree": {"sha": tree}})),
        None => failure(404),
    }
}

impl FakeGithub {
    /// The owner merges the pull request, as the App would: a squash commit on `main`.
    pub fn merge(&self, repository: &str, number: i32) {
        self.shared.refresh(repository);
        apply(&self.shared, repository, number).expect("the pull request merges");
    }

    /// Closes the pull request without a merge.
    pub fn close_pull(&self, repository: &str, number: i32) {
        let now = self.shared.clock.now();
        let mut inner = self.shared.lock();
        let pull = inner
            .pulls
            .iter_mut()
            .find(|pull| pull.repository == repository && pull.number == number)
            .expect("the pull request exists");
        pull.closed_at = Some(now);
        pull.updated_at = now;
    }

    /// Adds a commit with one new file to the branch, as someone else would, and returns it.
    pub fn commit_on(&self, repository: &str, branch: &str, path: &str) -> String {
        let dir = self.shared.repo_dir(repository);
        let index = dir.join("fixture-index");
        let index = Some(index.as_path());
        git(&dir, index, &["read-tree", branch], &[]).expect("read the branch");
        let blob = git(
            &dir,
            index,
            &["hash-object", "-w", "--stdin"],
            path.as_bytes(),
        )
        .expect("write the file");
        let entry = format!("100644,{blob},{path}");
        git(
            &dir,
            index,
            &["update-index", "--add", "--cacheinfo", &entry],
            &[],
        )
        .expect("stage the file");
        let tree = git(&dir, index, &["write-tree"], &[]).expect("write the tree");
        let commit = advance(&dir, branch, &tree, "someone else");
        self.shared.refresh(repository);
        commit
    }
}
