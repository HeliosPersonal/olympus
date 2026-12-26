//! agent-delivery T11, AC-11: the approved deploy workflow is dispatched through the GitHub App.
//! A fake GitHub on the loopback interface; no database and no live call.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use async_trait::async_trait;
use chrono::{DateTime, TimeDelta, Utc};
use olympus_app::{
    reads::ReadError,
    release::dispatch::{
        DispatchError, DispatchRequest, DispatchTarget, DispatchTargets, ReleaseDispatcher,
        WorkflowRunRef,
    },
};
use olympus_integrations::github::{
    GithubApp, GithubEndpoints, GithubReleaseDispatcher, HttpGithub, TokenMinter,
};
use olympus_testkit::{
    ManualClock,
    github::{Endpoint, FakeGithub, app_keys},
};
use serde_json::json;
use uuid::Uuid;

/// How long one call of the dispatcher may take.
const DEADLINE: Duration = Duration::from_secs(20);

const DEPLOY_REPOSITORY: &str = "HeliosPersonal/infrastructure-helios";
const OTHER_REPOSITORY: &str = "HeliosPersonal/constant-learning";
const UNCONFIGURED_REPOSITORY: &str = "HeliosPersonal/unconfigured";
const WORKFLOW: &str = "olympus-deploy.yml";
const WORKFLOW_PATH: &str = ".github/workflows/olympus-deploy.yml";
const TARGET: &str = "constant-learning-production";
/// The text of every injected failure of the fake.
const PROVIDER_TEXT: &str = "provider-text-that-must-not-leak";

fn decided_at() -> DateTime<Utc> {
    "2026-12-26T10:00:00Z".parse().expect("test instant")
}

/// The approvals that the dispatcher reads.
#[derive(Default)]
struct Targets {
    approvals: Mutex<HashMap<Uuid, DispatchTarget>>,
    broken: Mutex<bool>,
}

#[async_trait]
impl DispatchTargets for Targets {
    async fn target(&self, approval_id: Uuid) -> Result<Option<DispatchTarget>, ReadError> {
        if *self.broken.lock().unwrap_or_else(PoisonError::into_inner) {
            return Err(ReadError::new(std::io::Error::other("injected")));
        }
        let approvals = self
            .approvals
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        Ok(approvals.get(&approval_id).cloned())
    }
}

struct World {
    github: FakeGithub,
    clock: Arc<ManualClock>,
    targets: Arc<Targets>,
    dispatcher: GithubReleaseDispatcher,
}

async fn world() -> World {
    let clock = Arc::new(ManualClock::new(decided_at()));
    let github = FakeGithub::start(
        clock.clone(),
        &[DEPLOY_REPOSITORY, OTHER_REPOSITORY],
        &[(WORKFLOW_PATH, "name: deploy\n")],
    )
    .await;
    let app = GithubApp {
        app_id: 12_345,
        installation_id: 678,
        repositories: vec![DEPLOY_REPOSITORY.to_owned(), OTHER_REPOSITORY.to_owned()],
    };
    let minter =
        TokenMinter::new(app, &app_keys()[0].private_pem, clock.clone()).expect("the App key");
    let endpoints = GithubEndpoints {
        api_url: github.api_url(),
        git_url: github.git_url(),
    };
    let client = HttpGithub::new(endpoints, minter).expect("the client");
    let targets = Arc::new(Targets::default());
    let dispatcher = GithubReleaseDispatcher::new(client, targets.clone());
    World {
        github,
        clock,
        targets,
        dispatcher,
    }
}

impl World {
    /// Records one approval and returns the request that matches it.
    fn approve(&self, repository: &str, workflow_path: &str) -> DispatchRequest {
        let request = DispatchRequest {
            target: TARGET.to_owned(),
            image_digest: format!("sha256:{}", "1".repeat(64)),
            source_sha: "a".repeat(40),
            approval_id: olympus_testkit::new_id(),
        };
        let target = DispatchTarget {
            request: request.clone(),
            repository: repository.to_owned(),
            workflow_path: workflow_path.to_owned(),
            decided_at: decided_at(),
        };
        self.targets
            .approvals
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(request.approval_id, target);
        request
    }

    fn approved(&self) -> DispatchRequest {
        self.approve(DEPLOY_REPOSITORY, WORKFLOW_PATH)
    }

    async fn dispatch(&self, request: &DispatchRequest) -> Result<(), DispatchError> {
        tokio::time::timeout(DEADLINE, self.dispatcher.dispatch(request))
            .await
            .expect("the dispatch returns in time")
    }

    async fn find_run(&self, id: Uuid) -> Result<Option<WorkflowRunRef>, DispatchError> {
        tokio::time::timeout(DEADLINE, self.dispatcher.find_run(id))
            .await
            .expect("the lookup returns in time")
    }

    fn calls_of(&self, endpoint: Endpoint) -> usize {
        let calls = self.github.calls();
        calls.iter().filter(|c| c.endpoint == endpoint).count()
    }

    #[track_caller]
    fn assert_untouched(&self) {
        assert!(self.github.calls().is_empty(), "{:?}", self.github.calls());
        assert!(self.github.token_requests().is_empty());
    }
}

fn run_name(target: &str, approval_id: Uuid) -> String {
    format!("olympus-deploy {target} {approval_id}")
}

#[track_caller]
fn assert_rejected<T: std::fmt::Debug>(result: Result<T, DispatchError>, expected: &str) {
    match result {
        Err(DispatchError::Rejected(reason)) => assert_eq!(reason, expected),
        other => panic!("expected Rejected({expected}), got {other:?}"),
    }
}

#[track_caller]
fn assert_unknown<T: std::fmt::Debug>(result: Result<T, DispatchError>) {
    assert!(
        matches!(result, Err(DispatchError::Unknown)),
        "expected Unknown, got {result:?}"
    );
}

#[tokio::test]
async fn dispatch_uses_narrowed_actions_tokens() {
    let world = world().await;
    let request = world.approved();
    world.dispatch(&request).await.expect("dispatch");
    let token = |level: &str| json!({"repositories": ["infrastructure-helios"], "permissions": {"actions": level}});
    assert_eq!(
        world.github.token_requests(),
        [token("read"), token("write")]
    );
    let calls = world.github.calls();
    let endpoints: Vec<Endpoint> = calls.iter().map(|call| call.endpoint).collect();
    assert_eq!(
        endpoints,
        [
            Endpoint::Token,
            Endpoint::WorkflowRuns,
            Endpoint::Token,
            Endpoint::Dispatch
        ]
    );
    assert!(
        calls.iter().all(|call| (200..300).contains(&call.status)),
        "{calls:?}"
    );
}

#[tokio::test]
async fn dispatch_sends_exactly_four_inputs() {
    let world = world().await;
    let request = world.approved();
    world.dispatch(&request).await.expect("dispatch");
    let dispatches = world.github.dispatches();
    assert_eq!(dispatches.len(), 1);
    assert_eq!(dispatches[0].workflow, WORKFLOW);
    assert_eq!(dispatches[0].git_ref, "main");
    let calls = world.github.calls();
    let sent = calls
        .iter()
        .find(|call| call.endpoint == Endpoint::Dispatch)
        .expect("the dispatch call");
    assert_eq!(sent.repository, DEPLOY_REPOSITORY);
    assert_eq!(sent.body["ref"], "main");
    assert_eq!(
        sent.body["inputs"],
        json!({
            "target": request.target,
            "image_digest": request.image_digest,
            "source_sha": request.source_sha,
            "approval_id": request.approval_id.to_string(),
        })
    );
}

#[tokio::test]
async fn request_differing_from_approval_is_rejected() {
    let world = world().await;
    let approved = world.approved();
    let mut target = approved.clone();
    target.target = "other-production".to_owned();
    let mut digest = approved.clone();
    digest.image_digest = format!("sha256:{}", "2".repeat(64));
    let mut source = approved.clone();
    source.source_sha = "b".repeat(40);
    for request in [target, digest, source] {
        assert_rejected(world.dispatch(&request).await, "request_mismatch");
    }
    let mut unknown = approved.clone();
    unknown.approval_id = olympus_testkit::new_id();
    assert_rejected(world.dispatch(&unknown).await, "approval_not_found");
    assert_rejected(
        world.find_run(unknown.approval_id).await,
        "approval_not_found",
    );
    *world
        .targets
        .broken
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = true;
    assert_unknown(world.dispatch(&approved).await);
    assert_unknown(world.find_run(approved.approval_id).await);
    world.assert_untouched();
}

#[tokio::test]
async fn find_run_matches_run_name() {
    let world = world().await;
    let request = world.approved();
    let id = request.approval_id;
    let name = run_name(TARGET, id);
    let add =
        |workflow: &str, title: &str| world.github.add_run(DEPLOY_REPOSITORY, workflow, title);
    add(WORKFLOW, &run_name(TARGET, olympus_testkit::new_id()));
    add(WORKFLOW, &run_name("other-production", id));
    add("another.yml", &name);
    world.github.add_run(OTHER_REPOSITORY, WORKFLOW, &name);
    // Created before the listing starts, 300 s ahead of the decision.
    world.clock.set(decided_at() - TimeDelta::seconds(301));
    add(WORKFLOW, &name);
    world.clock.set(decided_at());
    let found = world.find_run(id).await.expect("lookup");
    assert!(found.is_none(), "{found:?}");

    // A clock of GitHub that is 300 s behind is still covered.
    world.clock.set(decided_at() - TimeDelta::seconds(300));
    let run_id = add(WORKFLOW, &name);
    world.clock.set(decided_at());
    let found = world.find_run(id).await.expect("lookup").expect("a run");
    assert_eq!(found.run_id, run_id.to_string());
    assert_eq!(found.status, "queued");
    world
        .github
        .complete_run(DEPLOY_REPOSITORY, run_id, "success");
    let found = world.find_run(id).await.expect("lookup").expect("a run");
    assert_eq!(found.status, "completed");

    let query = world.github.run_listing_queries().pop().expect("a listing");
    let pairs: BTreeMap<&str, &str> = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .collect();
    assert_eq!(pairs.get("event"), Some(&"workflow_dispatch"), "{query}");
    assert_eq!(pairs.get("branch"), Some(&"main"), "{query}");
    assert_eq!(pairs.get("per_page"), Some(&"100"), "{query}");
    assert!(pairs.contains_key("created"), "{query}");

    // A dispatch that finds its run sends nothing.
    world.dispatch(&request).await.expect("already dispatched");
    assert!(world.github.dispatches().is_empty());
    assert_eq!(world.calls_of(Endpoint::Dispatch), 0);

    // A full page without a match may hide the run.
    let other = world.approved();
    let listed_before = 3; // the two foreign runs and the run of `request`
    for _ in listed_before..99 {
        add(WORKFLOW, "olympus-deploy foreign");
    }
    let found = world.find_run(other.approval_id).await.expect("lookup");
    assert!(found.is_none(), "99 rows are a complete listing");
    add(WORKFLOW, "olympus-deploy foreign");
    assert_unknown(world.find_run(other.approval_id).await);
    assert_unknown(world.dispatch(&other).await);
    assert_eq!(world.calls_of(Endpoint::Dispatch), 0);
}

#[tokio::test]
async fn lost_response_causes_no_second_dispatch() {
    let world = world().await;
    let request = world.approved();
    world.github.lose_response(Endpoint::Dispatch, 1);
    assert_unknown(world.dispatch(&request).await);
    let run = world.find_run(request.approval_id).await.expect("lookup");
    let dispatched = world.github.dispatches();
    assert_eq!(dispatched.len(), 1);
    assert_eq!(
        run.expect("the run is listed").run_id,
        dispatched[0].run_id.to_string()
    );
    world.dispatch(&request).await.expect("already dispatched");
    assert_eq!(world.github.dispatches().len(), 1);

    // Without the listing nothing is written.
    let next = world.approved();
    world.github.fail_next(Endpoint::WorkflowRuns, 500);
    assert_unknown(world.dispatch(&next).await);
    world.github.fail_next(Endpoint::WorkflowRuns, 403);
    assert_rejected(world.dispatch(&next).await, "github_forbidden");
    assert_eq!(world.calls_of(Endpoint::Dispatch), 1);
    assert_eq!(world.github.dispatches().len(), 1);
}

#[tokio::test]
async fn provider_errors_map_to_rejected_or_unknown() {
    let world = world().await;
    let request = world.approved();
    let refused = [
        (401, "github_unauthorized"),
        (403, "github_forbidden"),
        (404, "github_not_found"),
        (422, "github_validation"),
    ];
    for (status, reason) in refused {
        let before = world.calls_of(Endpoint::Dispatch);
        world.github.fail_next(Endpoint::Dispatch, status);
        assert_rejected(world.dispatch(&request).await, reason);
        assert_eq!(world.calls_of(Endpoint::Dispatch), before + 1, "{status}");
    }
    for status in [408, 429, 500, 503] {
        let before = world.calls_of(Endpoint::Dispatch);
        world.github.fail_next(Endpoint::Dispatch, status);
        assert_unknown(world.dispatch(&request).await);
        assert_eq!(world.calls_of(Endpoint::Dispatch), before + 1, "{status}");
    }
    assert!(world.github.dispatches().is_empty());
}

#[tokio::test]
async fn errors_carry_no_secret() {
    let world = world().await;
    let request = world.approved();
    let mut errors = Vec::new();
    for (endpoint, status) in [
        (Endpoint::Dispatch, 422),
        (Endpoint::Dispatch, 500),
        (Endpoint::WorkflowRuns, 403),
        (Endpoint::Token, 401),
    ] {
        world.github.fail_next(endpoint, status);
        errors.push(world.dispatch(&request).await.expect_err("a failure"));
    }
    world.github.lose_response(Endpoint::Dispatch, 1);
    errors.push(world.dispatch(&request).await.expect_err("a lost answer"));

    let calls = world.github.calls().len();
    let unconfigured = world.approve(UNCONFIGURED_REPOSITORY, WORKFLOW_PATH);
    let refused = world.dispatch(&unconfigured).await;
    assert_rejected(
        world.find_run(unconfigured.approval_id).await,
        "github_repository_not_allowed",
    );
    assert_eq!(world.github.calls().len(), calls, "no HTTP call");
    let refused = refused.expect_err("refused");
    assert!(
        matches!(&refused, DispatchError::Rejected(reason) if reason == "github_repository_not_allowed"),
        "{refused:?}"
    );
    errors.push(refused);

    let tokens = world.github.issued_tokens();
    assert!(!tokens.is_empty());
    for error in errors {
        let text = format!("{error:?} {error}");
        assert!(!text.contains("PRIVATE KEY"), "{text}");
        assert!(!text.contains(PROVIDER_TEXT), "{text}");
        assert!(tokens.iter().all(|token| !text.contains(token)), "{text}");
    }
}

#[tokio::test]
async fn invalid_workflow_path_is_rejected() {
    let world = world().await;
    for path in [
        "scripts/deploy.yml",
        "olympus-deploy.yml",
        ".github/workflows/",
        ".github/workflows/nested/deploy.yml",
        ".github/workflows/deploy.sh",
    ] {
        let request = world.approve(DEPLOY_REPOSITORY, path);
        assert_rejected(world.dispatch(&request).await, "workflow_invalid");
    }
    world.assert_untouched();
}
