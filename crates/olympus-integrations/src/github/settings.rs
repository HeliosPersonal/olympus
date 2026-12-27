//! Which App, which repositories and where GitHub is.

use crate::settings::SettingsError;

const APP_ID: &str = "OLYMPUS_GITHUB_APP_ID";
const INSTALLATION_ID: &str = "OLYMPUS_GITHUB_APP_INSTALLATION_ID";
const REPOSITORIES: &str = "OLYMPUS_GITHUB_REPOSITORIES";
const API_URL: &str = "OLYMPUS_GITHUB_API_URL";
const GIT_URL: &str = "OLYMPUS_GITHUB_GIT_URL";
const DEFAULT_API_URL: &str = "https://api.github.com";
const DEFAULT_GIT_URL: &str = "https://github.com";
const MAX_REPOSITORIES: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GithubApp {
    pub app_id: u64,
    pub installation_id: u64,
    /// The `owner/name` of each repository that tokens are issued for.
    pub repositories: Vec<String>,
}

impl GithubApp {
    pub(super) fn from_lookup(get: &dyn Fn(&str) -> Option<String>) -> Result<Self, SettingsError> {
        Ok(Self {
            app_id: number(get, APP_ID)?,
            installation_id: number(get, INSTALLATION_ID)?,
            repositories: repositories(get)?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GithubEndpoints {
    pub api_url: String,
    pub git_url: String,
}

impl GithubEndpoints {
    pub fn from_lookup(get: &dyn Fn(&str) -> Option<String>) -> Result<Self, SettingsError> {
        Ok(Self {
            api_url: url(get, API_URL, DEFAULT_API_URL)?,
            git_url: url(get, GIT_URL, DEFAULT_GIT_URL)?,
        })
    }

    /// Fixture endpoints are available only in the isolated fixture artifact.
    #[cfg(feature = "delivery-fixture-dispatch")]
    pub fn fixture_from_lookup(
        get: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Self, SettingsError> {
        if get("OLYMPUS_ENV").as_deref() != Some("development") {
            return Err(SettingsError::Invalid("OLYMPUS_ENV"));
        }
        fn endpoint(
            get: &dyn Fn(&str) -> Option<String>,
            name: &'static str,
        ) -> Result<String, SettingsError> {
            let value = get(name).ok_or(SettingsError::Missing(name))?;
            let url = reqwest::Url::parse(&value).map_err(|_| SettingsError::Invalid(name))?;
            let valid = url.scheme() == "http"
                && url
                    .host_str()
                    .and_then(|host| host.parse::<std::net::IpAddr>().ok())
                    .is_some_and(|ip| ip.is_loopback())
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none();
            if !valid {
                return Err(SettingsError::Invalid(name));
            }
            Ok(value.trim_end_matches('/').to_owned())
        }
        Ok(Self {
            api_url: endpoint(get, API_URL)?,
            git_url: endpoint(get, GIT_URL)?,
        })
    }
}

fn number(get: &dyn Fn(&str) -> Option<String>, name: &'static str) -> Result<u64, SettingsError> {
    get(name)
        .ok_or(SettingsError::Missing(name))?
        .parse()
        .ok()
        .filter(|number| *number >= 1)
        .ok_or(SettingsError::Invalid(name))
}

fn repositories(get: &dyn Fn(&str) -> Option<String>) -> Result<Vec<String>, SettingsError> {
    let list = get(REPOSITORIES).ok_or(SettingsError::Missing(REPOSITORIES))?;
    let repositories: Vec<String> = list
        .split(',')
        .map(|r| r.trim().to_ascii_lowercase())
        .collect();
    let part = |part: &str| {
        !matches!(part, "" | "." | "..")
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
    };
    let valid = repositories.len() <= MAX_REPOSITORIES
        && repositories
            .iter()
            .enumerate()
            .all(|(i, name)| !repositories[..i].contains(name))
        && repositories.iter().all(|repository| {
            repository
                .split_once('/')
                .is_some_and(|(owner, name)| part(owner) && part(name))
        });
    valid
        .then_some(repositories)
        .ok_or(SettingsError::Invalid(REPOSITORIES))
}

/// An `https` address without a user, query or fragment, and without a trailing `/`.
fn url(
    get: &dyn Fn(&str) -> Option<String>,
    name: &'static str,
    default: &str,
) -> Result<String, SettingsError> {
    let Some(value) = get(name) else {
        return Ok(default.to_owned());
    };
    let valid = reqwest::Url::parse(&value).is_ok_and(|url| {
        url.scheme() == "https"
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
    });
    valid
        .then(|| value.trim_end_matches('/').to_owned())
        .ok_or(SettingsError::Invalid(name))
}
