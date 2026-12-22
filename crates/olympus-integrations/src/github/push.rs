//! `git push` of a recorded commit from a mirror. The token is only in the environment of the
//! process, never in its arguments or in the repository.

use std::{
    process::{Output, Stdio},
    time::Duration,
};

use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use nix::{
    sys::signal::{Signal, killpg},
    unistd::Pid,
};
use olympus_app::tools::{BranchPush, GithubError, InstallationToken, RemoteBranches};
use tokio::process::Command;

use super::{is_olympus_branch, is_sha, settings::GithubEndpoints};
use crate::command::git_in;

const TIME_LIMIT: Duration = Duration::from_secs(120);
/// Variables that would print the request with its credential, or ask someone for one.
const REMOVED: [&str; 9] = [
    "GIT_TRACE",
    "GIT_TRACE_CURL",
    "GIT_TRACE_PACKET",
    "GIT_TRACE2",
    "GIT_TRACE2_EVENT",
    "GIT_TRACE2_PERF",
    "GIT_CURL_VERBOSE",
    "GIT_ASKPASS",
    "SSH_ASKPASS",
];

pub struct GitCliRemote {
    endpoints: GithubEndpoints,
    limit: Duration,
}

impl GitCliRemote {
    pub fn new(endpoints: GithubEndpoints) -> Self {
        Self {
            endpoints,
            limit: TIME_LIMIT,
        }
    }

    /// Replaces the time limit of a push.
    pub fn with_timeout(mut self, limit: Duration) -> Self {
        self.limit = limit;
        self
    }

    fn command(&self, token: &InstallationToken, push: &BranchPush<'_>) -> Command {
        let url = &self.endpoints.git_url;
        let scheme = url.split_once("://").map_or("https", |(scheme, _)| scheme);
        let basic = STANDARD.encode(format!("x-access-token:{}", token.value()));
        let mut command = git_in(push.mirror_dir);
        for name in REMOVED {
            command.env_remove(name);
        }
        command
            .args(["-c", "credential.helper="])
            .args(["-c", "http.followRedirects=false"])
            .args(["-c", "http.proxy="])
            .args(["push", "--porcelain", "--no-verify"])
            .arg(format!("{url}/{}.git", token.repository()))
            // Without a leading `+` the push can only fast-forward.
            .arg(format!("{}:refs/heads/{}", push.head_sha, push.branch))
            .env("LC_ALL", "C")
            .env("GIT_ALLOW_PROTOCOL", scheme)
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "http.extraHeader")
            .env(
                "GIT_CONFIG_VALUE_0",
                format!("Authorization: Basic {basic}"),
            )
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Its own group, so that the transport helpers end with it.
            .process_group(0);
        command
    }

    async fn run(&self, mut command: Command) -> Result<Output, GithubError> {
        let child = command.spawn().map_err(|_| GithubError::Transport)?;
        let group = child
            .id()
            .and_then(|id| i32::try_from(id).ok())
            .map(Pid::from_raw);
        let mut running = Group(group);
        let output = tokio::time::timeout(self.limit, child.wait_with_output())
            .await
            .map_err(|_| GithubError::Timeout)?
            .map_err(|_| GithubError::Transport)?;
        running.0 = None;
        Ok(output)
    }
}

/// Kills the process group of a push that did not finish, also when the caller stops waiting.
struct Group(Option<Pid>);

impl Drop for Group {
    fn drop(&mut self) {
        if let Some(group) = self.0 {
            // The group may be gone already.
            killpg(group, Signal::SIGKILL).ok();
        }
    }
}

#[async_trait]
impl RemoteBranches for GitCliRemote {
    async fn push(
        &self,
        token: &InstallationToken,
        push: &BranchPush<'_>,
    ) -> Result<(), GithubError> {
        if !is_olympus_branch(push.branch) || !is_sha(push.head_sha) {
            return Err(GithubError::InvalidTarget);
        }
        let output = self.run(self.command(token, push)).await?;
        if output.status.success() {
            Ok(())
        } else {
            Err(failure(&output))
        }
    }
}

/// What a failed push means. The text of `git` goes no further than this.
fn failure(output: &Output) -> GithubError {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let refused = stdout.lines().any(|line| {
        line.starts_with('!') && (line.contains("[rejected]") || line.contains("[remote rejected]"))
    });
    if refused {
        return GithubError::Validation;
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let says = |text: &str| stderr.contains(text);
    if says("error: 403") {
        GithubError::Forbidden
    } else if says("error: 401") || says("Authentication failed") || says("could not read Username")
    {
        GithubError::Unauthorized
    } else if says("error: 404") || says("not found") {
        GithubError::NotFound
    } else {
        GithubError::Transport
    }
}
