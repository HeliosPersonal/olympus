//! Dispatches the deploy workflow of one recorded approval and finds its run.

use std::{collections::BTreeMap, sync::Arc};

use async_trait::async_trait;
use chrono::{SecondsFormat, TimeDelta};
use olympus_app::{
    release::dispatch::{
        DispatchError, DispatchRequest, DispatchTarget, DispatchTargets, ReleaseDispatcher,
        WorkflowRunRef,
    },
    tools::{GithubApi, GithubError, InstallationToken},
};
use reqwest::Method;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{HttpGithub, is_plain_branch};

const WORKFLOW_DIRECTORY: &str = ".github/workflows/";
/// The branch that the deploy workflow runs on.
const BRANCH: &str = "main";
/// A listing of this size may be cut.
const PAGE: usize = 100;
/// How far the clock of GitHub may be behind the decision time.
const SKEW: TimeDelta = TimeDelta::seconds(300);

pub struct GithubReleaseDispatcher {
    github: HttpGithub,
    targets: Arc<dyn DispatchTargets>,
}

/// An approval whose workflow file can be named in a path.
struct Approved {
    target: DispatchTarget,
    workflow: String,
}

impl GithubReleaseDispatcher {
    pub fn new(github: HttpGithub, targets: Arc<dyn DispatchTargets>) -> Self {
        Self { github, targets }
    }

    async fn load(&self, approval_id: Uuid) -> Result<DispatchTarget, DispatchError> {
        self.targets
            .target(approval_id)
            .await
            .map_err(|_| DispatchError::Unknown)?
            .ok_or_else(|| rejected("approval_not_found"))
    }

    async fn token(
        &self,
        approved: &Approved,
        level: &'static str,
    ) -> Result<InstallationToken, DispatchError> {
        let permissions = BTreeMap::from([("actions", level)]);
        self.github
            .installation_token(&approved.target.repository, &permissions)
            .await
            .map_err(refused)
    }

    /// The run that carries the run name of the approval.
    async fn listed_run(
        &self,
        approved: &Approved,
    ) -> Result<Option<WorkflowRunRef>, DispatchError> {
        let request = &approved.target.request;
        let name = format!("olympus-deploy {} {}", request.target, request.approval_id);
        let since = (approved.target.decided_at - SKEW).to_rfc3339_opts(SecondsFormat::Secs, true);
        let created = format!(">={since}");
        let query = [
            ("event", "workflow_dispatch"),
            ("branch", BRANCH),
            ("created", created.as_str()),
            ("per_page", "100"),
        ];
        let token = self.token(approved, "read").await?;
        let path = format!("/actions/workflows/{}/runs", approved.workflow);
        let answer = self
            .github
            .repo(&token, Method::GET, &path, &query, None)
            .await
            .and_then(|answer| answer.json(200))
            .map_err(refused)?;
        let runs = answer["workflow_runs"]
            .as_array()
            .ok_or(DispatchError::Unknown)?;
        match runs
            .iter()
            .find(|run| run["display_title"] == name.as_str())
        {
            Some(run) => run_ref(run).map(Some),
            None if runs.len() >= PAGE => Err(DispatchError::Unknown),
            None => Ok(None),
        }
    }

    async fn send(&self, approved: &Approved) -> Result<(), DispatchError> {
        let request = &approved.target.request;
        let body = json!({"ref": BRANCH, "inputs": {
            "target": request.target,
            "image_digest": request.image_digest,
            "source_sha": request.source_sha,
            "approval_id": request.approval_id.to_string(),
        }});
        let token = self.token(approved, "write").await?;
        let path = format!("/actions/workflows/{}/dispatches", approved.workflow);
        let answer = self
            .github
            .repo(&token, Method::POST, &path, &[], Some(body))
            .await
            .map_err(refused)?;
        match answer.status {
            200 | 204 => Ok(()),
            _ => Err(DispatchError::Unknown),
        }
    }
}

#[async_trait]
impl ReleaseDispatcher for GithubReleaseDispatcher {
    async fn dispatch(&self, req: &DispatchRequest) -> Result<(), DispatchError> {
        let target = self.load(req.approval_id).await?;
        let approved = &target.request;
        if req.target != approved.target
            || req.image_digest != approved.image_digest
            || req.source_sha != approved.source_sha
        {
            return Err(rejected("request_mismatch"));
        }
        let approved = Approved::new(target)?;
        if self.listed_run(&approved).await?.is_some() {
            return Ok(());
        }
        self.send(&approved).await
    }

    async fn find_run(&self, approval_id: Uuid) -> Result<Option<WorkflowRunRef>, DispatchError> {
        let approved = Approved::new(self.load(approval_id).await?)?;
        self.listed_run(&approved).await
    }
}

impl Approved {
    fn new(target: DispatchTarget) -> Result<Self, DispatchError> {
        let workflow = target
            .workflow_path
            .strip_prefix(WORKFLOW_DIRECTORY)
            // The file name is one plain segment of the path.
            .filter(|file| !file.contains('/') && is_plain_branch(file))
            .filter(|file| file.ends_with(".yml") || file.ends_with(".yaml"))
            .ok_or_else(|| rejected("workflow_invalid"))?
            .to_owned();
        Ok(Self { target, workflow })
    }
}

fn run_ref(run: &Value) -> Result<WorkflowRunRef, DispatchError> {
    let (Some(run_id), Some(status)) = (run["id"].as_u64(), run["status"].as_str()) else {
        return Err(DispatchError::Unknown);
    };
    Ok(WorkflowRunRef {
        run_id: run_id.to_string(),
        status: status.to_owned(),
    })
}

fn rejected(reason: &str) -> DispatchError {
    DispatchError::Rejected(reason.to_owned())
}

/// A definite answer refuses; anything else leaves the outcome open.
fn refused(error: GithubError) -> DispatchError {
    match error {
        // A request timeout says nothing about what was done.
        GithubError::Rejected(408) => DispatchError::Unknown,
        error if error.is_definite() => rejected(&format!("github_{}", error.label())),
        _ => DispatchError::Unknown,
    }
}
