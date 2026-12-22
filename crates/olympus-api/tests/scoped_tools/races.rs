//! A write of the record that arrives while reconciliation reads must win over that read.

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use async_trait::async_trait;
use axum::http::StatusCode;
use olympus_app::tools::{
    GithubApi, GithubError, InstallationToken, NewPullRequest, PullRequestInfo, PullRequestPatch,
    PullRequestReconciler, RECONCILE_EVERY, ReconcileReport, WorkflowRunInfo,
};
use olympus_domain::tools::{CheckRun, OperationRole, Permissions, Review, ToolGrant};
use olympus_postgres::tools::PgPullRequests;
use olympus_testkit::github::sign;
use serde_json::{Value, json};
use tokio::sync::Notify;

use crate::support::{REPO, WEBHOOK_SECRET, World, deliver, webhook_fixture};

/// Holds a pass after its last read and before it writes.
#[derive(Default)]
struct Gate {
    reached: Notify,
    resume: Notify,
}

/// The real client, with a gate after `reviews`, which is the last read of a pass.
struct Gated {
    inner: Arc<dyn GithubApi>,
    gate: Arc<Gate>,
    /// The last read fails, so the pass postpones the row.
    fail: bool,
}

#[async_trait]
impl GithubApi for Gated {
    async fn installation_token(
        &self,
        repository: &str,
        permissions: &Permissions,
    ) -> Result<InstallationToken, GithubError> {
        self.inner.installation_token(repository, permissions).await
    }

    async fn branch_head(
        &self,
        token: &InstallationToken,
        branch: &str,
    ) -> Result<Option<String>, GithubError> {
        self.inner.branch_head(token, branch).await
    }

    async fn create_pull_request(
        &self,
        token: &InstallationToken,
        new: &NewPullRequest<'_>,
    ) -> Result<PullRequestInfo, GithubError> {
        self.inner.create_pull_request(token, new).await
    }

    async fn update_pull_request(
        &self,
        token: &InstallationToken,
        number: i32,
        patch: &PullRequestPatch<'_>,
    ) -> Result<PullRequestInfo, GithubError> {
        self.inner.update_pull_request(token, number, patch).await
    }

    async fn pull_request(
        &self,
        token: &InstallationToken,
        number: i32,
    ) -> Result<PullRequestInfo, GithubError> {
        self.inner.pull_request(token, number).await
    }

    async fn find_pull_request(
        &self,
        token: &InstallationToken,
        head: &str,
    ) -> Result<Option<PullRequestInfo>, GithubError> {
        self.inner.find_pull_request(token, head).await
    }

    async fn check_runs(
        &self,
        token: &InstallationToken,
        head_sha: &str,
    ) -> Result<Vec<CheckRun>, GithubError> {
        self.inner.check_runs(token, head_sha).await
    }

    async fn reviews(
        &self,
        token: &InstallationToken,
        number: i32,
    ) -> Result<Vec<Review>, GithubError> {
        let reviews = self.inner.reviews(token, number).await;
        self.gate.reached.notify_one();
        self.gate.resume.notified().await;
        if self.fail {
            return Err(GithubError::Server(500));
        }
        reviews
    }

    async fn dispatch_workflow(
        &self,
        token: &InstallationToken,
        workflow: &str,
        git_ref: &str,
        inputs: &BTreeMap<String, String>,
    ) -> Result<Option<u64>, GithubError> {
        self.inner
            .dispatch_workflow(token, workflow, git_ref, inputs)
            .await
    }

    async fn workflow_runs(
        &self,
        token: &InstallationToken,
        head_sha: &str,
    ) -> Result<Vec<WorkflowRunInfo>, GithubError> {
        self.inner.workflow_runs(token, head_sha).await
    }
}

fn reconciler(world: &World, github: Arc<dyn GithubApi>) -> PullRequestReconciler {
    let records = Arc::new(PgPullRequests::new(
        world.db.app.clone(),
        world.clock.clone(),
    ));
    PullRequestReconciler::new(records, github, world.clock.clone(), RECONCILE_EVERY)
}

/// Runs one pass and `meanwhile` between its reads and its write.
async fn raced_pass(
    world: &World,
    fail: bool,
    meanwhile: impl Future<Output = ()>,
) -> ReconcileReport {
    let gate = Arc::new(Gate::default());
    let github = Arc::new(Gated {
        inner: world.client(),
        gate: gate.clone(),
        fail,
    });
    let reconciler = reconciler(world, github);
    let writer = async {
        gate.reached.notified().await;
        meanwhile.await;
        gate.resume.notify_one();
    };
    let both = async { tokio::join!(reconciler.pass(10), writer) };
    let (report, ()) = tokio::time::timeout(Duration::from_secs(30), both)
        .await
        .expect("the pass reaches its last read");
    report.expect("a pass")
}

async fn next_pass(world: &World) -> ReconcileReport {
    reconciler(world, world.client())
        .pass(10)
        .await
        .expect("a pass")
}

/// A developer pull request that is due, whose checks pass and that is approved.
async fn opened() -> (World, ToolGrant, String) {
    let world = World::new().await;
    let developer = OperationRole::Developer;
    let head = world.work(developer, &[("src/a.rs", "// a\n")]).await;
    let grant = world.grant(developer).await;
    world.push(&grant, "d-push", &head).await;
    world.open(&grant, "d-open").await;
    world
        .github
        .set_check_runs(REPO, &head, &[("completed", Some("success"))]);
    world.github.add_review(REPO, 7, "lead", "APPROVED");
    (world, grant, head)
}

/// A `check_suite` delivery for `head`.
async fn check_suite(world: &World, delivery: &str, head: &str, conclusion: &str) {
    let mut payload: Value =
        serde_json::from_slice(&webhook_fixture("suite_failure")).expect("fixture JSON");
    payload["check_suite"]["head_sha"] = json!(head);
    payload["check_suite"]["conclusion"] = json!(conclusion);
    let body = serde_json::to_vec(&payload).expect("serialize");
    let signature = sign(WEBHOOK_SECRET, &body);
    let (status, _) = deliver(
        &world.webhook_router(),
        "check_suite",
        delivery,
        &signature,
        body,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
}

fn lost() -> ReconcileReport {
    ReconcileReport {
        checked: 1,
        changed: 0,
        failures: 0,
    }
}

/// The next pass reads the row that stayed due and stores what GitHub says now.
async fn assert_repaired(world: &World, head: &str, check_state: &str) {
    let report = next_pass(world).await;
    assert_eq!((report.checked, report.failures), (1, 0));
    let row = world.pull_row(7).await;
    assert_eq!(row.head_sha, head);
    assert_eq!(row.check_state, check_state);
    assert_eq!(row.review_state, "approved");
    assert_eq!(row.reconcile_after, Some(world.now() + RECONCILE_EVERY));
}

#[tokio::test]
async fn a_failure_webhook_during_a_pass_wins() {
    let (world, _, head) = opened().await;
    let report = raced_pass(&world, false, async {
        world
            .github
            .set_check_runs(REPO, &head, &[("completed", Some("failure"))]);
        check_suite(&world, "late-failure", &head, "failure").await;
    })
    .await;
    assert_eq!(report, lost());
    let row = world.pull_row(7).await;
    assert_eq!(
        row.check_state, "failure",
        "the older success is not stored"
    );
    assert_eq!(
        row.review_state, "none",
        "nothing of the older read is stored"
    );
    assert_eq!(row.reconcile_after, Some(world.now()), "still due");
    assert_repaired(&world, &head, "failure").await;
}

#[tokio::test]
async fn an_unchanged_matching_webhook_during_a_pass_wins() {
    let (world, _, head) = opened().await;
    check_suite(&world, "first-failure", &head, "failure").await;
    // The pass still sees the success of before; a second failure changes no column.
    let report = raced_pass(&world, false, async {
        world
            .github
            .set_check_runs(REPO, &head, &[("completed", Some("failure"))]);
        check_suite(&world, "second-failure", &head, "failure").await;
    })
    .await;
    assert_eq!(report, lost());
    let row = world.pull_row(7).await;
    assert_eq!(
        row.check_state, "failure",
        "the older success is not stored"
    );
    assert_eq!(row.reconcile_after, Some(world.now()), "still due");
    assert_repaired(&world, &head, "failure").await;
}

#[tokio::test]
async fn a_push_during_a_pass_wins() {
    let (world, grant, _) = opened().await;
    let developer = OperationRole::Developer;
    let next = world.work(developer, &[("src/b.rs", "// b\n")]).await;
    let report = raced_pass(&world, false, async {
        world.push(&grant, "d-push-2", &next).await;
    })
    .await;
    assert_eq!(report, lost());
    let row = world.pull_row(7).await;
    assert_eq!(row.head_sha, next, "the old head does not return");
    assert_eq!(row.check_state, "pending");
    assert!(!row.protected_flagged);
    assert_eq!(row.reconcile_after, Some(world.now()), "still due");
    world
        .github
        .set_check_runs(REPO, &next, &[("completed", Some("success"))]);
    assert_repaired(&world, &next, "success").await;
}

#[tokio::test]
async fn a_failed_read_does_not_postpone_a_newer_write() {
    let (world, _, head) = opened().await;
    let report = raced_pass(&world, true, async {
        world
            .github
            .set_check_runs(REPO, &head, &[("completed", Some("failure"))]);
        check_suite(&world, "late-failure", &head, "failure").await;
    })
    .await;
    assert_eq!(report, lost());
    let row = world.pull_row(7).await;
    assert_eq!(row.check_state, "failure");
    assert_eq!(row.reconcile_after, Some(world.now()), "still due");
    assert_repaired(&world, &head, "failure").await;
}

async fn revision(world: &World) -> i64 {
    world
        .count("SELECT revision FROM olympus.pull_request WHERE number = 7")
        .await
}

#[tokio::test]
async fn every_update_of_a_row_adds_one_revision() {
    let (world, grant, head) = opened().await;
    assert_eq!(revision(&world).await, 0);
    check_suite(&world, "changes", &head, "failure").await;
    assert_eq!(revision(&world).await, 1, "a webhook that changes the row");
    check_suite(&world, "changes-nothing", &head, "failure").await;
    assert_eq!(revision(&world).await, 2, "a webhook that only matches");
    check_suite(&world, "other-head", &"c".repeat(40), "failure").await;
    assert_eq!(revision(&world).await, 2, "a webhook that does not match");
    let developer = OperationRole::Developer;
    let next = world.work(developer, &[("src/b.rs", "// b\n")]).await;
    world.push(&grant, "d-push-2", &next).await;
    assert_eq!(revision(&world).await, 3, "a push");
    assert_eq!(next_pass(&world).await.checked, 1);
    assert_eq!(revision(&world).await, 4, "a stored read");
    world.advance(300);
    world
        .github
        .fail_next(olympus_testkit::github::Endpoint::PrRead, 500);
    assert_eq!(next_pass(&world).await.failures, 1);
    assert_eq!(revision(&world).await, 5, "a postponed row");
}
