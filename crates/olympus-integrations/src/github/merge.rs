//! The requests that merge a pull request into `main` and build the merged commit.

use std::collections::BTreeMap;

use async_trait::async_trait;
use chrono::{DateTime, SecondsFormat, Utc};
use olympus_app::{
    delivery::candidate::{MainRun, MergeApi, MergePull},
    tools::{GithubError, InstallationToken},
};
use olympus_domain::tools::PrState;
use reqwest::Method;
use serde_json::json;

use super::{
    HttpGithub,
    api::{list, optional_text, text},
    is_plain_branch, is_sha,
};

const MAIN: &str = "main";

/// The path of a workflow. The file name is one plain segment.
fn workflow_path(file: &str, rest: &str) -> Result<String, GithubError> {
    if file.contains('/') || !is_plain_branch(file) {
        return Err(GithubError::InvalidTarget);
    }
    Ok(format!("/actions/workflows/{file}/{rest}"))
}

#[async_trait]
impl MergeApi for HttpGithub {
    async fn merge_pull(
        &self,
        token: &InstallationToken,
        number: i32,
    ) -> Result<MergePull, GithubError> {
        let path = format!("/pulls/{number}");
        let answer = self
            .repo(token, Method::GET, &path, &[], None)
            .await?
            .json(200)?;
        let merged = answer["merged"].as_bool().ok_or(GithubError::Unreadable)?;
        let state = match (merged, answer["state"].as_str()) {
            (true, _) => PrState::Merged,
            (false, Some("open")) => PrState::Open,
            (false, Some("closed")) => PrState::Closed,
            _ => return Err(GithubError::Unreadable),
        };
        Ok(MergePull {
            state,
            head_sha: text(&answer["head"]["sha"])?,
            base_ref: text(&answer["base"]["ref"])?,
            merge_commit_sha: optional_text(&answer["merge_commit_sha"])?,
        })
    }

    async fn merge(
        &self,
        token: &InstallationToken,
        number: i32,
        head_sha: &str,
    ) -> Result<(), GithubError> {
        if !is_sha(head_sha) {
            return Err(GithubError::InvalidTarget);
        }
        let path = format!("/pulls/{number}/merge");
        let body = json!({"sha": head_sha, "merge_method": "squash"});
        self.repo(token, Method::PUT, &path, &[], Some(body))
            .await?
            .json(200)
            .map(drop)
    }

    async fn commit_tree(
        &self,
        token: &InstallationToken,
        sha: &str,
    ) -> Result<String, GithubError> {
        if !is_sha(sha) {
            return Err(GithubError::InvalidTarget);
        }
        let path = format!("/git/commits/{sha}");
        let answer = self
            .repo(token, Method::GET, &path, &[], None)
            .await?
            .json(200)?;
        text(&answer["tree"]["sha"])
    }

    async fn dispatch_on_main(
        &self,
        token: &InstallationToken,
        workflow_file: &str,
        inputs: &BTreeMap<String, String>,
    ) -> Result<(), GithubError> {
        let path = workflow_path(workflow_file, "dispatches")?;
        let body = json!({"ref": MAIN, "inputs": inputs});
        let answer = self
            .repo(token, Method::POST, &path, &[], Some(body))
            .await?;
        match answer.status {
            200 | 204 => Ok(()),
            _ => Err(GithubError::Unreadable),
        }
    }

    async fn main_runs(
        &self,
        token: &InstallationToken,
        workflow_file: &str,
        since: DateTime<Utc>,
    ) -> Result<Vec<MainRun>, GithubError> {
        let path = workflow_path(workflow_file, "runs")?;
        let created = format!(">={}", since.to_rfc3339_opts(SecondsFormat::Secs, true));
        let query = [
            ("event", "workflow_dispatch"),
            ("branch", MAIN),
            ("created", created.as_str()),
            ("per_page", "100"),
        ];
        let answer = self
            .repo(token, Method::GET, &path, &query, None)
            .await?
            .json(200)?;
        list(&answer["workflow_runs"])?
            .iter()
            .map(|run| {
                Ok(MainRun {
                    display_title: text(&run["display_title"])?,
                    status: text(&run["status"])?,
                    conclusion: optional_text(&run["conclusion"])?,
                })
            })
            .collect()
    }
}
