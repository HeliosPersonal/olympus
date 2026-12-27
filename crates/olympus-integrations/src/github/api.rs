//! The GitHub REST requests that Olympus makes.

use std::{collections::BTreeMap, time::Duration};

use async_trait::async_trait;
use olympus_app::tools::{
    GithubApi, GithubError, InstallationToken, NewPullRequest, PullRequestInfo, PullRequestPatch,
    WorkflowRunInfo,
};
use olympus_domain::tools::{CheckRun, Permissions, PrState, Review};
use reqwest::{Client, Method};
use serde_json::{Map, Value, json};

use super::{
    client::{self, Answer, Call, TOTAL_LIMIT},
    is_olympus_branch, is_plain_branch, is_sha,
    minter::TokenMinter,
    settings::GithubEndpoints,
};

/// A list that reaches this size may be cut, so it is not used.
const PAGE: usize = 100;

pub struct HttpGithub {
    http: Client,
    endpoints: GithubEndpoints,
    minter: TokenMinter,
    limit: Duration,
}

impl HttpGithub {
    pub fn new(endpoints: GithubEndpoints, minter: TokenMinter) -> Result<Self, reqwest::Error> {
        Ok(Self {
            http: client::build()?,
            endpoints,
            minter,
            limit: TOTAL_LIMIT,
        })
    }

    /// Replaces the time limit of each request.
    pub fn with_timeout(mut self, limit: Duration) -> Self {
        self.limit = limit;
        self
    }

    async fn send(
        &self,
        bearer: &str,
        method: Method,
        path: &str,
        query: &[(&str, &str)],
        body: Option<Value>,
    ) -> Result<Answer, GithubError> {
        let call = Call {
            method,
            url: format!("{}{path}", self.endpoints.api_url),
            query,
            body,
            bearer,
            limit: self.limit,
        };
        client::send(&self.http, call).await
    }

    /// A request below the repository of the token.
    pub(super) async fn repo(
        &self,
        token: &InstallationToken,
        method: Method,
        path: &str,
        query: &[(&str, &str)],
        body: Option<Value>,
    ) -> Result<Answer, GithubError> {
        let path = format!("/repos/{}{path}", token.repository());
        self.send(token.value(), method, &path, query, body).await
    }
}

#[async_trait]
impl GithubApi for HttpGithub {
    async fn installation_token(
        &self,
        repository: &str,
        permissions: &Permissions,
    ) -> Result<InstallationToken, GithubError> {
        let app = self.minter.app();
        let name = app
            .repositories
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(repository))
            .then(|| repository.split_once('/'))
            .flatten()
            .map(|(_, name)| name)
            .ok_or(GithubError::RepositoryNotAllowed)?;
        let jwt = self.minter.sign().map_err(|_| GithubError::SigningFailed)?;
        let path = format!("/app/installations/{}/access_tokens", app.installation_id);
        let body = json!({"repositories": [name], "permissions": permissions});
        let answer = self
            .send(&jwt, Method::POST, &path, &[], Some(body))
            .await?
            .json(201)?;
        let token = text(&answer["token"])?;
        if !is_narrow(&answer, repository, permissions) {
            return Err(GithubError::TokenTooBroad);
        }
        Ok(InstallationToken::new(token, repository.to_owned()))
    }

    async fn branch_head(
        &self,
        token: &InstallationToken,
        branch: &str,
    ) -> Result<Option<String>, GithubError> {
        if !is_plain_branch(branch) {
            return Err(GithubError::InvalidTarget);
        }
        let path = format!("/git/ref/heads/{branch}");
        match self.repo(token, Method::GET, &path, &[], None).await {
            Ok(answer) => Ok(Some(text(&answer.json(200)?["object"]["sha"])?)),
            Err(GithubError::NotFound) => Ok(None),
            Err(error) => Err(error),
        }
    }

    async fn create_pull_request(
        &self,
        token: &InstallationToken,
        new: &NewPullRequest<'_>,
    ) -> Result<PullRequestInfo, GithubError> {
        if !is_olympus_branch(new.head) {
            return Err(GithubError::InvalidTarget);
        }
        let body = json!({
            "head": new.head,
            "base": new.base,
            "title": new.title,
            "body": new.body,
        });
        let answer = self
            .repo(token, Method::POST, "/pulls", &[], Some(body))
            .await?;
        pull_request(&answer.json(201)?)
    }

    async fn update_pull_request(
        &self,
        token: &InstallationToken,
        number: i32,
        patch: &PullRequestPatch<'_>,
    ) -> Result<PullRequestInfo, GithubError> {
        let mut body = Map::new();
        for (key, value) in [("title", patch.title), ("body", patch.body)] {
            if let Some(value) = value {
                body.insert(key.to_owned(), value.into());
            }
        }
        let path = format!("/pulls/{number}");
        let answer = self
            .repo(token, Method::PATCH, &path, &[], Some(body.into()))
            .await?;
        pull_request(&answer.json(200)?)
    }

    async fn pull_request(
        &self,
        token: &InstallationToken,
        number: i32,
    ) -> Result<PullRequestInfo, GithubError> {
        let path = format!("/pulls/{number}");
        let answer = self.repo(token, Method::GET, &path, &[], None).await?;
        pull_request(&answer.json(200)?)
    }

    async fn find_pull_request(
        &self,
        token: &InstallationToken,
        head: &str,
    ) -> Result<Option<PullRequestInfo>, GithubError> {
        let owner = token.repository().split('/').next().unwrap_or_default();
        let head = format!("{owner}:{head}");
        let query = [
            ("head", head.as_str()),
            ("state", "all"),
            ("sort", "created"),
            ("direction", "desc"),
            ("per_page", "1"),
        ];
        let answer = self
            .repo(token, Method::GET, "/pulls", &query, None)
            .await?
            .json(200)?;
        list(&answer)?.first().map(pull_request).transpose()
    }

    async fn check_runs(
        &self,
        token: &InstallationToken,
        head_sha: &str,
    ) -> Result<Vec<CheckRun>, GithubError> {
        if !is_sha(head_sha) {
            return Err(GithubError::InvalidTarget);
        }
        let path = format!("/commits/{head_sha}/check-runs");
        let query = [("filter", "latest"), ("per_page", "100")];
        let answer = self
            .repo(token, Method::GET, &path, &query, None)
            .await?
            .json(200)?;
        if answer["total_count"]
            .as_u64()
            .is_none_or(|total| total > PAGE as u64)
        {
            return Err(GithubError::Unreadable);
        }
        list(&answer["check_runs"])?
            .iter()
            .map(|run| {
                Ok(CheckRun {
                    status: text(&run["status"])?,
                    conclusion: optional_text(&run["conclusion"])?,
                })
            })
            .collect()
    }

    async fn reviews(
        &self,
        token: &InstallationToken,
        number: i32,
    ) -> Result<Vec<Review>, GithubError> {
        let path = format!("/pulls/{number}/reviews");
        let query = [("per_page", "100")];
        let answer = self
            .repo(token, Method::GET, &path, &query, None)
            .await?
            .json(200)?;
        let reviews = list(&answer)?;
        if reviews.len() >= PAGE {
            return Err(GithubError::Unreadable);
        }
        reviews
            .iter()
            .map(|review| {
                Ok(Review {
                    user: optional_text(&review["user"]["login"])?.unwrap_or_default(),
                    state: text(&review["state"])?,
                })
            })
            .collect()
    }

    async fn dispatch_workflow(
        &self,
        token: &InstallationToken,
        workflow: &str,
        git_ref: &str,
        inputs: &BTreeMap<String, String>,
    ) -> Result<Option<u64>, GithubError> {
        // The file name is one segment of the path.
        if !is_olympus_branch(git_ref) || workflow.contains('/') || !is_plain_branch(workflow) {
            return Err(GithubError::InvalidTarget);
        }
        let path = format!("/actions/workflows/{workflow}/dispatches");
        let body = json!({"ref": git_ref, "inputs": inputs, "return_run_details": true});
        let answer = self
            .repo(token, Method::POST, &path, &[], Some(body))
            .await?;
        if answer.status == 204 {
            return Ok(None);
        }
        answer.json(200)?["workflow_run_id"]
            .as_u64()
            .map(Some)
            .ok_or(GithubError::Unreadable)
    }

    async fn workflow_runs(
        &self,
        token: &InstallationToken,
        head_sha: &str,
    ) -> Result<Vec<WorkflowRunInfo>, GithubError> {
        let query = [
            ("head_sha", head_sha),
            ("event", "workflow_dispatch"),
            ("per_page", "100"),
        ];
        let answer = self
            .repo(token, Method::GET, "/actions/runs", &query, None)
            .await?
            .json(200)?;
        list(&answer["workflow_runs"])?
            .iter()
            .map(|run| {
                Ok(WorkflowRunInfo {
                    run_id: run["id"].as_u64().ok_or(GithubError::Unreadable)?,
                    display_title: text(&run["display_title"])?,
                    head_sha: text(&run["head_sha"])?,
                    status: text(&run["status"])?,
                    conclusion: optional_text(&run["conclusion"])?,
                })
            })
            .collect()
    }
}

/// Whether the token holds no more than was asked, on the one repository that was asked for.
fn is_narrow(answer: &Value, repository: &str, asked: &Permissions) -> bool {
    let permissions = answer["permissions"].as_object().is_some_and(|granted| {
        granted.iter().all(|(name, level)| {
            let level = level.as_str();
            match asked.get(name.as_str()) {
                Some(&"write") => matches!(level, Some("read" | "write")),
                Some(asked) => level == Some(asked),
                None => name == "metadata" && level == Some("read"),
            }
        })
    });
    let repositories = answer["repositories"].as_array().is_some_and(|granted| {
        matches!(granted.as_slice(), [only] if only["full_name"]
            .as_str()
            .is_some_and(|name| name.eq_ignore_ascii_case(repository)))
    });
    permissions && repositories
}

pub(super) fn text(value: &Value) -> Result<String, GithubError> {
    value
        .as_str()
        .map(str::to_owned)
        .ok_or(GithubError::Unreadable)
}

/// A string, or `None` for a null or absent value.
pub(super) fn optional_text(value: &Value) -> Result<Option<String>, GithubError> {
    match value {
        Value::Null => Ok(None),
        value => text(value).map(Some),
    }
}

pub(super) fn list(value: &Value) -> Result<&Vec<Value>, GithubError> {
    value.as_array().ok_or(GithubError::Unreadable)
}

fn pull_request(value: &Value) -> Result<PullRequestInfo, GithubError> {
    let state = match (value["state"].as_str(), value["merged_at"].is_null()) {
        (Some("open" | "closed"), false) => PrState::Merged,
        (Some("open"), true) => PrState::Open,
        (Some("closed"), true) => PrState::Closed,
        _ => return Err(GithubError::Unreadable),
    };
    Ok(PullRequestInfo {
        number: value["number"]
            .as_i64()
            .and_then(|number| i32::try_from(number).ok())
            .ok_or(GithubError::Unreadable)?,
        url: text(&value["html_url"])?,
        head_ref: text(&value["head"]["ref"])?,
        base_ref: text(&value["base"]["ref"])?,
        head_sha: text(&value["head"]["sha"])?,
        title: text(&value["title"])?,
        body: optional_text(&value["body"])?.unwrap_or_default(),
        state,
        updated_at: value["updated_at"]
            .as_str()
            .and_then(|at| at.parse().ok())
            .ok_or(GithubError::Unreadable)?,
    })
}
