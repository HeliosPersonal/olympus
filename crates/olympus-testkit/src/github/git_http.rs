//! Repository-scoped smart HTTP, served by Git upload-pack and receive-pack.

use std::{io::Write, process::Stdio, sync::Arc};

use axum::{
    body::{Body, Bytes},
    http::{HeaderMap, Method, header},
    response::Response,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;

use super::{
    Endpoint,
    rest::{broken, failure, injected},
    state::{Shared, git_command},
};

const ADVERTISEMENT: &str = "application/x-git-receive-pack-advertisement";
const RESULT: &str = "application/x-git-receive-pack-result";
const UPLOAD_ADVERTISEMENT: &str = "application/x-git-upload-pack-advertisement";
const UPLOAD_RESULT: &str = "application/x-git-upload-pack-result";

/// The token of a `Basic` header for the user `x-access-token`.
fn password(headers: &HeaderMap) -> Option<String> {
    let encoded = headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Basic ")?;
    let decoded = String::from_utf8(STANDARD.decode(encoded).ok()?).ok()?;
    decoded.strip_prefix("x-access-token:").map(str::to_owned)
}

fn run_pack(
    shared: &Shared,
    repository: &str,
    service: &str,
    advertise: bool,
    input: &[u8],
) -> Vec<u8> {
    let mut command = git_command();
    command.args([service, "--stateless-rpc"]);
    if advertise {
        command.arg("--advertise-refs");
    }
    let mut child = command
        .arg(shared.repo_dir(repository))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("run git receive-pack");
    let mut stdin = child.stdin.take().expect("stdin is piped");
    // A refused push may close the pipe before it has read everything.
    let _ = stdin.write_all(input);
    drop(stdin);
    child
        .wait_with_output()
        .expect("git receive-pack ends")
        .stdout
}

fn pack_response(content_type: &str, body: Vec<u8>) -> Response {
    Response::builder()
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, "no-cache")
        .body(Body::from(body))
        .expect("a valid response")
}

pub(super) async fn handle(
    shared: Arc<Shared>,
    method: &Method,
    path: &str,
    query: &str,
    headers: &HeaderMap,
    body: Bytes,
) -> Response {
    let segments: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let ["git", owner, name, rest @ ..] = segments.as_slice() else {
        return failure(404);
    };
    let Some(name) = name.strip_suffix(".git") else {
        return failure(404);
    };
    let repository = format!("{owner}/{name}");
    let advertise = *method == Method::GET && rest == ["info", "refs"];
    let requested = url::form_urlencoded::parse(query.as_bytes())
        .find_map(|(key, value)| (key == "service").then(|| value.into_owned()));
    let upload = (advertise && requested.as_deref() == Some("git-upload-pack"))
        || (*method == Method::POST && rest == ["git-upload-pack"]);
    let push = (advertise && requested.as_deref() == Some("git-receive-pack"))
        || (*method == Method::POST && rest == ["git-receive-pack"]);
    if !upload && !push {
        return failure(404);
    }
    let endpoint = if upload {
        Endpoint::Fetch
    } else {
        Endpoint::Push
    };
    let service = if upload {
        "upload-pack"
    } else {
        "receive-pack"
    };
    let permission = if upload { "read" } else { "write" };
    let advertisement = if upload {
        UPLOAD_ADVERTISEMENT
    } else {
        ADVERTISEMENT
    };
    let result_type = if upload { UPLOAD_RESULT } else { RESULT };
    let refuse = |status: u16| {
        shared
            .lock()
            .record(endpoint, &repository, status, Value::Null);
        let mut response = failure(status);
        if status == 401 {
            response.headers_mut().insert(
                header::WWW_AUTHENTICATE,
                "Basic realm=\"fake\"".parse().expect("a header value"),
            );
        }
        response
    };
    // An injected failure meets the advertisement, so that nothing is applied.
    let fault = advertise.then(|| shared.lock().fault(endpoint)).flatten();
    if let Some(fault) = fault {
        shared.lock().record(endpoint, &repository, 0, Value::Null);
        return injected(fault).await;
    }
    if !shared.has_repository(&repository) {
        return refuse(404);
    }
    let token = password(headers);
    if let Some(status) = shared.refusal(token.as_deref(), &repository, ("contents", permission)) {
        return refuse(status);
    }
    let worker = shared.clone();
    let target = repository.clone();
    // A large push starts with a probe that changes nothing.
    let probe = push && !advertise && body.as_ref() == b"0000";
    let output = tokio::task::spawn_blocking(move || {
        let output = run_pack(&worker, &target, service, advertise, &body);
        if push && !advertise {
            worker.refresh(&target);
        }
        output
    })
    .await
    .expect("git receive-pack finished");
    if advertise {
        let header = format!("# service=git-{service}\n");
        let mut framed = format!("{:04x}{header}0000", header.len() + 4).into_bytes();
        framed.extend(output);
        if upload {
            shared
                .lock()
                .record(endpoint, &repository, 200, Value::Null);
        }
        return pack_response(advertisement, framed);
    }
    if probe {
        return pack_response(result_type, output);
    }
    let lost = {
        let mut inner = shared.lock();
        inner.record(endpoint, &repository, 200, Value::Null);
        inner.loses(endpoint)
    };
    if lost {
        broken(200, result_type)
    } else {
        pack_response(result_type, output)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::BTreeMap,
        path::Path,
        process::{Command, Output},
        sync::Arc,
    };

    use super::super::{FakeGithub, basic_authorization};
    use crate::ManualClock;

    fn git(token: &str, args: &[&str]) -> Output {
        Command::new("git")
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "http.extraHeader")
            .env(
                "GIT_CONFIG_VALUE_0",
                format!("Authorization: {}", basic_authorization(token)),
            )
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .output()
            .expect("run git")
    }

    fn text(path: &Path) -> &str {
        path.to_str().expect("UTF-8 path")
    }

    #[tokio::test]
    async fn smart_http_fetch_respects_repository_and_read_scope() {
        let github = FakeGithub::start(
            Arc::new(ManualClock::new(chrono::DateTime::UNIX_EPOCH)),
            &["fixture/first", "fixture/other"],
            &[("README.md", "synthetic\n")],
        )
        .await;
        let read = github.shared.issue(
            "fixture/first",
            BTreeMap::from([("contents".into(), "read".into())]),
        );
        let none = github.shared.issue("fixture/first", BTreeMap::new());
        let dir = tempfile::tempdir().expect("fixture");
        let mirror = dir.path().join("mirror.git");
        let first = format!("{}/fixture/first.git", github.git_url());
        let other = format!("{}/fixture/other.git", github.git_url());
        let clone = git(
            &read,
            &["clone", "--quiet", "--bare", &first, text(&mirror)],
        );
        assert!(
            clone.status.success(),
            "read-scoped clone: {}",
            String::from_utf8_lossy(&clone.stderr)
        );
        let actual = git(
            &read,
            &["--git-dir", text(&mirror), "rev-parse", "refs/heads/main"],
        );
        assert!(actual.status.success());
        assert_eq!(
            String::from_utf8_lossy(&actual.stdout).trim(),
            github.branch_tip("fixture/first", "main").expect("fixture")
        );
        // A later fetch must advance an existing bare mirror, not just clone once.
        let source = github.repo_dir("fixture/first");
        let head = github.branch_tip("fixture/first", "main").expect("fixture");
        let tree = git(
            &read,
            &[
                "--git-dir",
                text(&source),
                "rev-parse",
                &format!("{head}^{{tree}}"),
            ],
        );
        assert!(tree.status.success());
        let tree = String::from_utf8(tree.stdout)
            .expect("fixture")
            .trim()
            .to_owned();
        let commit = git(
            &read,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "--git-dir",
                text(&source),
                "commit-tree",
                &tree,
                "-p",
                &head,
                "-m",
                "next fixture revision",
            ],
        );
        assert!(
            commit.status.success(),
            "{}",
            String::from_utf8_lossy(&commit.stderr)
        );
        let next = String::from_utf8(commit.stdout)
            .expect("fixture")
            .trim()
            .to_owned();
        assert!(
            git(
                &read,
                &[
                    "--git-dir",
                    text(&source),
                    "update-ref",
                    "refs/heads/main",
                    &next
                ]
            )
            .status
            .success()
        );
        let fetched = git(
            &read,
            &[
                "--git-dir",
                text(&mirror),
                "fetch",
                &first,
                "+refs/heads/*:refs/heads/*",
            ],
        );
        assert!(
            fetched.status.success(),
            "{}",
            String::from_utf8_lossy(&fetched.stderr)
        );
        let refreshed = git(
            &read,
            &["--git-dir", text(&mirror), "rev-parse", "refs/heads/main"],
        );
        assert_eq!(String::from_utf8_lossy(&refreshed.stdout).trim(), next);
        let push = git(
            &read,
            &[
                "--git-dir",
                text(&mirror),
                "push",
                &first,
                "refs/heads/main:refs/heads/forbidden",
            ],
        );
        assert!(!push.status.success(), "read-only token must not push");
        assert!(github.branch_tip("fixture/first", "forbidden").is_none());
        let cross = git(&read, &["ls-remote", &other]);
        assert!(
            !cross.status.success(),
            "token must not read another repository"
        );
        let unscoped = git(&none, &["ls-remote", &first]);
        assert!(
            !unscoped.status.success(),
            "token without contents permission must not read"
        );
    }
}
