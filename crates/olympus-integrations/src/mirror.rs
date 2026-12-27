//! The bare mirror of each project repository under the repository cache.

use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    process::Output,
    time::Duration,
};

use async_trait::async_trait;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use olympus_app::tools::InstallationToken;
use olympus_app::worktrees::mirror::{HostedMirror, MirrorError, MirrorHead, RepositoryMirror};
use olympus_domain::project::is_valid_slug;
use tokio::process::Command;

use crate::{
    command::{git, git_in, stderr, stdout},
    settings::WorktreeSettings,
};

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(600);
const REMOTE_HEAD: &str = "refs/remotes/origin/HEAD";
const FETCH_REPOSITORY: &str = "olympus-fetch-repository";

pub struct GitMirror {
    cache: PathBuf,
    timeout: Duration,
}

impl GitMirror {
    pub fn new(settings: &WorktreeSettings) -> Self {
        Self {
            cache: settings.repo_cache.clone(),
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// Replaces the time limit of each `git` call.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Fetch using an installation token without putting it in arguments or persisted config.
    pub async fn fetch_github(
        &self,
        slug: &str,
        endpoints: &crate::github::GithubEndpoints,
        token: &InstallationToken,
    ) -> Result<MirrorHead, MirrorError> {
        let url =
            reqwest::Url::parse(&endpoints.git_url).map_err(|_| MirrorError::InvalidRemote)?;
        let secure = url.scheme() == "https";
        #[cfg(feature = "delivery-fixture-dispatch")]
        let secure = secure
            || (url.scheme() == "http"
                && url
                    .host_str()
                    .and_then(|host| host.parse::<std::net::IpAddr>().ok())
                    .is_some_and(|ip| ip.is_loopback()));
        if !secure
            || url.username() != ""
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(MirrorError::InvalidRemote);
        }
        let remote = format!("{}/{}.git", endpoints.git_url, token.repository());
        let dir = self.dir(slug)?;
        // The marker survives a refresh of the same repository, so readers keep the last head.
        // It is dropped before an origin change and after a failed fetch.
        let marker = dir.join(FETCH_REPOSITORY);
        let repository = token.repository().to_ascii_lowercase();
        match tokio::fs::read_to_string(&marker).await {
            Ok(bound) if bound == repository => {}
            Ok(_) => remove_marker(&marker).await?,
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let fetched = self.fetch_bound(slug, &dir, &url, &remote, token).await;
        if fetched.is_err() {
            remove_marker(&marker).await?;
        }
        fetched
    }

    async fn fetch_bound(
        &self,
        slug: &str,
        dir: &Path,
        url: &reqwest::Url,
        remote: &str,
        token: &InstallationToken,
    ) -> Result<MirrorHead, MirrorError> {
        let auth = format!(
            "Authorization: Basic {}",
            STANDARD.encode(format!("x-access-token:{}", token.value()))
        );
        let prepare = |command: &mut Command| {
            command
                .args([
                    "-c",
                    "credential.helper=",
                    "-c",
                    "http.followRedirects=false",
                    "-c",
                    "http.proxy=",
                ])
                .env("GIT_ALLOW_PROTOCOL", url.scheme())
                .env("GIT_CONFIG_COUNT", "1")
                .env("GIT_CONFIG_KEY_0", "http.extraHeader")
                .env("GIT_CONFIG_VALUE_0", &auth)
                .env_remove("GIT_TRACE")
                .env_remove("GIT_TRACE_CURL")
                .env_remove("GIT_CURL_VERBOSE")
                .env_remove("GIT_ASKPASS")
                .env_remove("SSH_ASKPASS");
        };
        let mut ls = git();
        prepare(&mut ls);
        ls.args(["ls-remote", "--symref", remote, "HEAD"]);
        let output = self.run(ls).await?;
        if !output.status.success() {
            return Err(MirrorError::Git("remote query failed".into()));
        }
        let listing = stdout(&output);
        let branch = listing
            .lines()
            .find_map(|line| {
                line.strip_prefix("ref: refs/heads/")
                    .and_then(|line| line.strip_suffix("\tHEAD"))
            })
            .ok_or(MirrorError::NoDefaultBranch)?;
        if !listing
            .lines()
            .any(|line| line.ends_with("\tHEAD") && !line.starts_with("ref:"))
        {
            return Err(MirrorError::NoDefaultBranch);
        }
        self.ensure_bare(dir).await?;
        let mut fetch = git_in(dir);
        prepare(&mut fetch);
        fetch.args([
            "fetch",
            "--quiet",
            "--prune",
            "--no-tags",
            "--no-recurse-submodules",
            "--no-write-fetch-head",
            remote,
            "+refs/heads/*:refs/remotes/origin/*",
        ]);
        if !self.run(fetch).await?.status.success() {
            return Err(MirrorError::Git("remote fetch failed".into()));
        }
        let mut head = git_in(dir);
        head.args([
            "symbolic-ref",
            REMOTE_HEAD,
            &format!("refs/remotes/origin/{branch}"),
        ]);
        self.succeed(head).await?;
        let head = self
            .default_head(slug)
            .await?
            .ok_or(MirrorError::NoDefaultBranch)?;
        let marker = dir.join(FETCH_REPOSITORY);
        let temporary = dir.join("olympus-fetch-repository.tmp");
        tokio::fs::write(&temporary, token.repository().to_ascii_lowercase()).await?;
        tokio::fs::rename(temporary, marker).await?;
        Ok(head)
    }

    fn dir(&self, slug: &str) -> Result<PathBuf, MirrorError> {
        if !is_valid_slug(slug) {
            return Err(MirrorError::InvalidSlug);
        }
        Ok(self.cache.join(format!("{slug}.git")))
    }

    async fn run(&self, command: Command) -> Result<Output, MirrorError> {
        tokio::time::timeout(self.timeout, crate::command::output(command))
            .await
            .map_err(|_| MirrorError::Timeout)?
            .map_err(MirrorError::Io)
    }

    async fn succeed(&self, command: Command) -> Result<Output, MirrorError> {
        let output = self.run(command).await?;
        if !output.status.success() {
            return Err(MirrorError::Git(stderr(&output)));
        }
        Ok(output)
    }

    /// The default branch that the remote names, when it has a commit.
    async fn remote_default_branch(&self, url: &str) -> Result<String, MirrorError> {
        let mut command = git();
        command.args(["ls-remote", "--symref", url, "HEAD"]);
        let listing = stdout(&self.succeed(command).await?);
        let mut branch = None;
        let mut has_commit = false;
        for line in listing.lines() {
            match line.split_once('\t') {
                Some((value, "HEAD")) => match value.strip_prefix("ref: refs/heads/") {
                    Some(name) => branch = Some(name.to_owned()),
                    None => has_commit = true,
                },
                _ => continue,
            }
        }
        branch
            .filter(|_| has_commit)
            .ok_or(MirrorError::NoDefaultBranch)
    }

    async fn ensure_bare(&self, dir: &Path) -> Result<(), MirrorError> {
        match tokio::fs::symlink_metadata(dir).await {
            Err(error) if error.kind() == ErrorKind::NotFound => {
                let mut command = git();
                command.args(["init", "--quiet", "--bare"]).arg(dir);
                self.succeed(command).await?;
            }
            Err(error) => return Err(error.into()),
            Ok(_) => {
                let mut command = git_in(dir);
                command.args(["rev-parse", "--is-bare-repository"]);
                let output = self.run(command).await?;
                if !output.status.success() || stdout(&output) != "true" {
                    return Err(MirrorError::NotBareRepository(dir.to_path_buf()));
                }
            }
        }
        Ok(())
    }
}

async fn remove_marker(marker: &Path) -> std::io::Result<()> {
    match tokio::fs::remove_file(marker).await {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// An absolute path, a `file://` URL, or an `https://` URL without user information.
fn is_allowed_remote(url: &str) -> bool {
    if url.chars().any(char::is_control) {
        return false;
    }
    if let Some(rest) = url.strip_prefix("https://") {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        return !authority.is_empty() && !authority.contains('@');
    }
    url.starts_with("file://") || Path::new(url).is_absolute()
}

/// [`GitMirror`] bound to the Git endpoints of the hosting service.
pub struct GithubMirror {
    mirror: GitMirror,
    endpoints: crate::github::GithubEndpoints,
}

impl GithubMirror {
    pub fn new(mirror: GitMirror, endpoints: crate::github::GithubEndpoints) -> Self {
        Self { mirror, endpoints }
    }
}

#[async_trait]
impl HostedMirror for GithubMirror {
    async fn refresh(&self, slug: &str, token: &InstallationToken) -> Result<(), MirrorError> {
        self.mirror
            .fetch_github(slug, &self.endpoints, token)
            .await
            .map(|_| ())
    }
}

#[async_trait]
impl RepositoryMirror for GitMirror {
    async fn fetch(&self, slug: &str, remote_url: &str) -> Result<MirrorHead, MirrorError> {
        let dir = self.dir(slug)?;
        if !is_allowed_remote(remote_url) {
            return Err(MirrorError::InvalidRemote);
        }
        let branch = self.remote_default_branch(remote_url).await?;
        self.ensure_bare(&dir).await?;
        // Upstream branches stay apart from the role branches, so pruning cannot reach those.
        let mut command = git_in(&dir);
        command.args([
            "fetch",
            "--quiet",
            "--prune",
            "--no-tags",
            "--no-recurse-submodules",
            "--no-write-fetch-head",
            remote_url,
            "+refs/heads/*:refs/remotes/origin/*",
        ]);
        self.succeed(command).await?;
        let mut command = git_in(&dir);
        command.args([
            "symbolic-ref",
            REMOTE_HEAD,
            &format!("refs/remotes/origin/{branch}"),
        ]);
        self.succeed(command).await?;
        self.default_head(slug)
            .await?
            .ok_or(MirrorError::NoDefaultBranch)
    }

    async fn default_head(&self, slug: &str) -> Result<Option<MirrorHead>, MirrorError> {
        let dir = self.dir(slug)?;
        if !tokio::fs::try_exists(&dir).await? {
            return Ok(None);
        }
        let mut command = git_in(&dir);
        command.args(["symbolic-ref", "--quiet", REMOTE_HEAD]);
        let output = self.run(command).await?;
        // Exit 1: the mirror has no default branch yet.
        if output.status.code() == Some(1) {
            return Ok(None);
        }
        if !output.status.success() {
            return Err(MirrorError::Git(stderr(&output)));
        }
        let target = stdout(&output);
        let branch = target
            .strip_prefix("refs/remotes/origin/")
            .ok_or_else(|| MirrorError::Git(format!("unexpected default branch {target:?}")))?
            .to_owned();
        let mut command = git_in(&dir);
        command.args(["rev-parse", "--verify", &format!("{target}^{{commit}}")]);
        let sha = stdout(&self.succeed(command).await?);
        Ok(Some(MirrorHead { branch, sha }))
    }

    async fn default_head_for_repository(
        &self,
        slug: &str,
        repository: &str,
    ) -> Result<Option<MirrorHead>, MirrorError> {
        let marker = self.dir(slug)?.join(FETCH_REPOSITORY);
        let expected = repository.to_ascii_lowercase();
        let matches = |value: &str| value == expected;
        match tokio::fs::read_to_string(&marker).await {
            Ok(value) if matches(&value) => {}
            Ok(_) => return Ok(None),
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        }
        let head = self.default_head(slug).await?;
        match tokio::fs::read_to_string(marker).await {
            Ok(value) if matches(&value) => Ok(head),
            Ok(_) => Ok(None),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }
}
