//! How a submitted Job ends: the answers of the cluster, a lost lease and an expired account.

use std::{collections::BTreeSet, sync::Arc};

use futures::future::join_all;
use olympus_app::{
    agent_jobs::JobEnd,
    agent_jobs::ports::JobCluster,
    execution::{Claim, StepEngine},
};
use olympus_domain::{domain::status::RunStatus, workflow::step_result::CommitOutcome};
use olympus_integrations::kubernetes::KubeJobCluster;
use olympus_testkit::{ManualClock, fixtures::insert_ready_steps};
use serde_json::{Value, json};

use crate::{
    fake_cluster::FakeCluster,
    submit::receipt,
    support::{
        PAST_THE_LEASE, World, actor, claim_step, count_calls, describe, fixtures, outcome_case,
        position, request, run_while, settings, settle, start, submitted, wait_until,
    },
};

const CASES: [&str; 21] = [
    "auth_expired",
    "deadline",
    "evicted",
    "failed_after_exit_zero",
    "failed_while_creating",
    "failure_target",
    "finishing",
    "image_pull",
    "image_pull_young",
    "init_image_pull",
    "invalid_image",
    "invalid_output",
    "killed",
    "no_pod",
    "no_pod_young",
    "oom",
    "quota",
    "refused_at_admission",
    "running",
    "succeeded",
    "vanished",
];

/// The outcomes after which the Job is removed, because it may still run or come back.
const REMOVED: [&str; 3] = ["image_pull_failed", "pod_missing", "deadline_exceeded"];

async fn check_case(world: &World, case: &str, claim: Claim) {
    let account = case.replace('_', "-");
    let grant = world.open(claim.project_id, &account).await;
    let cluster = FakeCluster::start(world.clock.clone()).await;
    let expected = outcome_case(case);
    let envelope = world.envelope(&claim);

    let play = async {
        settle(&cluster, &claim, case).await;
        if expected["outcome"].is_null() {
            // The run goes on: it asks for the pods again and again.
            let seen = count_calls(&cluster.calls(), "GET", "/pods");
            wait_until("more polls", || {
                count_calls(&cluster.calls(), "GET", "/pods") >= seen + 3
            })
            .await;
            settle(&cluster, &claim, "succeeded").await;
        }
    };
    let runner = world.runner_of(&cluster);
    let end = run_while(&runner, &request(&claim, grant, &envelope), play).await;

    let JobEnd::Finished(outcome) = &end else {
        panic!("{case}: {}", describe(&end));
    };
    let label = expected["outcome"].as_str().unwrap_or("succeeded");
    assert_eq!(outcome.label(), label, "{case}");
    assert_eq!(
        serde_json::to_value(outcome.failure_class()).expect("class JSON"),
        expected["class"],
        "{case}"
    );
    world.assert_finished(claim.attempt_id, label).await;
    let left = usize::from(!REMOVED.contains(&label));
    assert_eq!(cluster.jobs().len(), left, "{case}: Jobs left");
    assert_eq!(count_calls(&cluster.calls(), "POST", "/jobs"), 1, "{case}");
}

#[tokio::test]
async fn cluster_answers_become_outcomes() {
    let dir = fixtures().join("agent-jobs/outcomes");
    let files: BTreeSet<String> = std::fs::read_dir(dir)
        .expect("read the outcome fixtures")
        .map(|entry| entry.expect("an entry").path())
        .map(|path| path.file_stem().expect("a name").to_string_lossy().into())
        .collect();
    assert_eq!(files, CASES.map(str::to_owned).into());

    let world = World::bare().await;
    // Claimed one by one: a queue hands out any ready step.
    let mut checks = Vec::new();
    for case in CASES {
        let step = insert_ready_steps(&world.db, 1, start()).await[0];
        let claim = claim_step(&world.db, &world.clock, step).await;
        checks.push(check_case(&world, case, claim));
    }
    join_all(checks).await;
}

/// The pod of a check Job waits in an init container, so no container of the Job ever starts.
#[tokio::test]
async fn init_container_pull_failure_is_observed() {
    let world = World::bare().await;
    let steps = insert_ready_steps(&world.db, 1, start()).await;
    let spare = claim_step(&world.db, &world.clock, steps[0]).await;
    let cluster = FakeCluster::start(world.clock.clone()).await;
    let grant = world.open(spare.project_id, "init-pull").await;
    let envelope = world.envelope(&spare);
    let play = settle(&cluster, &spare, "init_image_pull");
    let runner = world.runner_of(&cluster);
    let end = run_while(&runner, &request(&spare, grant, &envelope), play).await;
    assert_eq!(describe(&end), "finished:image_pull_failed");
}

#[tokio::test]
async fn a_job_past_its_deadline_is_removed() {
    let (world, grants) = World::ready().await;
    let claim = &world.claims[0][0];
    let envelope = world.envelope(claim);
    // Stands for the dispatcher, which keeps the lease alive.
    sqlx::query("UPDATE olympus.step SET lease_expires_at = $2 WHERE id = $1")
        .bind(claim.step_id.as_uuid())
        .bind(start() + chrono::TimeDelta::days(1))
        .execute(&world.db.admin)
        .await
        .expect("extend the lease");
    let play = async {
        submitted(&world.cluster, claim).await;
        // 600 s of work, 600 s around it and 300 s of patience.
        world.advance(1_500);
        let seen = count_calls(&world.cluster.calls(), "GET", "/pods");
        wait_until("more polls", || {
            count_calls(&world.cluster.calls(), "GET", "/pods") >= seen + 3
        })
        .await;
        world.advance(1);
    };
    let request = request(claim, grants[0], &envelope);
    let end = run_while(&world.runner(), &request, play).await;
    assert_eq!(describe(&end), "finished:deadline_exceeded");
    assert!(world.cluster.jobs().is_empty());
    world
        .assert_finished(claim.attempt_id, "deadline_exceeded")
        .await;
}

#[tokio::test]
async fn lost_lease_deletes_the_job() {
    let (world, grants) = World::ready().await;
    let claim = &world.claims[0][0];
    let envelope = world.envelope(claim);
    let play = async {
        submitted(&world.cluster, claim).await;
        world.advance(PAST_THE_LEASE);
    };
    let request = request(claim, grants[0], &envelope);
    let end = run_while(&world.runner(), &request, play).await;
    assert_eq!(describe(&end), "finished:lease_lost");
    assert!(world.cluster.jobs().is_empty());
    assert!(world.cluster.secrets().is_empty());
    world.assert_finished(claim.attempt_id, "lease_lost").await;
}

#[tokio::test]
async fn previous_job_goes_before_the_next_attempt() {
    for reads in [3, 1_000] {
        let (world, grants) = World::ready().await;
        let cluster = &world.cluster;
        let first = &world.claims[0][0];
        let step = first.step_id;
        let envelope = world.envelope(first);
        let abandoned = {
            let runner = world.runner();
            let request = request(first, grants[0], &envelope);
            tokio::select! {
                _ = runner.run(&request) => panic!("the first Job never ends"),
                name = submitted(cluster, first) => name,
            }
        };
        assert_eq!(cluster.job_names(), std::slice::from_ref(&abandoned));

        world.advance(PAST_THE_LEASE);
        let second = world.claim_again(step).await;
        assert_ne!(second.attempt_id, first.attempt_id);
        cluster.linger(reads);
        let runner = world.runner();
        let envelope = world.envelope(&second);
        let request = request(&second, grants[0], &envelope);
        if reads == 1_000 {
            let end = run_while(&runner, &request, async {}).await;
            assert_eq!(describe(&end), "finished:cluster_unavailable");
            assert_eq!(count_calls(&cluster.calls(), "POST", "/jobs"), 1);
            let row = world.row(first.attempt_id).await.expect("a row");
            assert_ne!(row.0, "finished", "the old Job is still there");
            continue;
        }
        let end = run_while(&runner, &request, settle(cluster, &second, "succeeded")).await;
        assert_eq!(describe(&end), "finished:succeeded");
        let calls = cluster.calls();
        let deleted = position(&calls, 0, |c| c.is("DELETE", &abandoned));
        let gone = position(&calls, deleted, |c| {
            c.is("GET", &abandoned) && c.status == 404
        });
        let created = position(&calls, 0, |c| {
            c.is("POST", "/jobs") && !c.body.contains(&abandoned)
        });
        assert!(gone < created, "the old Job is gone first");
        assert_eq!(count_calls(&calls, "POST", "/jobs"), 2);
        world.assert_finished(first.attempt_id, "deleted").await;
        world.assert_finished(second.attempt_id, "succeeded").await;
    }
}

#[tokio::test]
async fn auth_expiry_parks_the_step() {
    let (world, grants) = World::ready().await;
    // Both are claimed already: a blocked run hands out no claims.
    let [claim, second] = &world.claims[0];
    let envelope = world.envelope(claim);
    let end = run_while(
        &world.runner(),
        &request(claim, grants[0], &envelope),
        settle(&world.cluster, claim, "auth_expired"),
    )
    .await;
    assert_eq!(describe(&end), "finished:auth_expired");
    let committed = world
        .execution()
        .commit_result(&actor(), receipt(claim, end.step_result()))
        .await
        .expect("commit");
    assert!(
        matches!(
            committed,
            CommitOutcome::Committed {
                run_status: RunStatus::Blocked,
                ..
            }
        ),
        "{committed:?}"
    );

    let (account, status): (uuid::Uuid, String) =
        sqlx::query_as("SELECT id, status FROM olympus.provider_account WHERE project_id = $1")
            .bind(claim.project_id.as_uuid())
            .fetch_one(&world.db.admin)
            .await
            .expect("read the account");
    assert_eq!(status, "auth_expired");
    let expected = json!({
        "schema_version": 1,
        "account_id": account,
        "attempt_id": claim.attempt_id,
    });
    assert_eq!(world.audits("agent.account.auth_expired").await, [expected]);
    let parked: (String, Option<String>, String, Option<String>) = sqlx::query_as(
        "SELECT s.status::text, s.status_reason, r.status::text, r.status_reason \
         FROM olympus.step s JOIN olympus.run r ON r.id = s.run_id WHERE s.id = $1",
    )
    .bind(claim.step_id.as_uuid())
    .fetch_one(&world.db.admin)
    .await
    .expect("read the step");
    let reason = Some("auth_expired".to_owned());
    assert_eq!(
        parked,
        (
            "blocked".to_owned(),
            reason.clone(),
            "blocked".to_owned(),
            reason
        )
    );
    let findings: Vec<Value> =
        sqlx::query_scalar("SELECT to_jsonb(kind) FROM olympus.finding WHERE run_id = $1")
            .bind(claim.run_id.as_uuid())
            .fetch_all(&world.db.admin)
            .await
            .expect("read the findings");
    assert_eq!(findings, [json!("auth_expired")]);

    let calls = world.cluster.calls().len();
    let envelope = world.envelope(second);
    let request = request(second, grants[0], &envelope);
    let end = run_while(&world.runner(), &request, async {}).await;
    assert_eq!(describe(&end), "finished:auth_expired");
    assert_eq!(world.cluster.calls().len(), calls, "no cluster call");
    assert_eq!(world.row(second.attempt_id).await, None);
    assert_eq!(world.audits("agent.account.auth_expired").await.len(), 1);
}

#[tokio::test]
async fn a_disabled_account_stays_disabled() {
    let (world, grants) = World::ready().await;
    let claim = &world.claims[0][0];
    let envelope = world.envelope(claim);
    let play = async {
        submitted(&world.cluster, claim).await;
        // The owner takes the account out of use while its Job runs.
        sqlx::query(
            "UPDATE olympus.provider_account SET status = 'disabled' WHERE project_id = $1",
        )
        .bind(claim.project_id.as_uuid())
        .execute(&world.db.admin)
        .await
        .expect("disable the account");
        settle(&world.cluster, claim, "auth_expired").await;
    };
    let request = request(claim, grants[0], &envelope);
    let end = run_while(&world.runner(), &request, play).await;
    assert_eq!(describe(&end), "finished:auth_expired");
    world
        .assert_finished(claim.attempt_id, "auth_expired")
        .await;
    let status: String =
        sqlx::query_scalar("SELECT status FROM olympus.provider_account WHERE project_id = $1")
            .bind(claim.project_id.as_uuid())
            .fetch_one(&world.db.admin)
            .await
            .expect("read the account");
    assert_eq!(status, "disabled");
    assert!(world.audits("agent.account.auth_expired").await.is_empty());
}

/// What the adapter reads from a pod with these statuses. No database.
async fn observed(init: Value, agent: Value) -> (Option<i32>, Option<String>) {
    let clock = Arc::new(ManualClock::new(start()));
    let cluster = FakeCluster::start(clock).await;
    let dir = tempfile::tempdir().expect("token dir");
    let client = KubeJobCluster::new(cluster.connection(dir.path()), settings()).expect("client");
    cluster.put_job("job", &json!({}));
    cluster.apply(
        "job",
        &json!({"job_age_seconds": 60, "job_status": {}, "pods": [{"age_seconds": 60, "status": {
            "phase": "Running",
            "initContainerStatuses": init,
            "containerStatuses": [{"name": "agent", "state": agent}],
        }}]}),
    );
    let pod = client
        .observe("job")
        .await
        .expect("observe")
        .and_then(|job| job.pod)
        .expect("a pod");
    let code = pod.terminated.map(|ended| ended.exit_code);
    (code, pod.waiting_reason)
}

fn ended(code: i32) -> Value {
    json!({"terminated": {"exitCode": code, "reason": "Error"}})
}

/// The credential container is an init container; the sandbox sidecar is stopped with the pod.
#[tokio::test]
async fn cli_container_exit_is_classified() {
    for code in 10..=15 {
        let init = json!([
            {"name": "prepare", "state": ended(0)},
            {"name": "sandbox", "state": ended(137)},
            {"name": "cli", "state": ended(code)},
        ]);
        let waiting = json!({"waiting": {"reason": "PodInitializing"}});
        assert_eq!(observed(init, waiting).await, (Some(code), None));
    }
}

#[tokio::test]
async fn sandbox_exit_is_ignored() {
    for sandbox in [
        ended(137),
        json!({"waiting": {"reason": "PodInitializing"}}),
    ] {
        let init = json!([
            {"name": "prepare", "state": ended(0)},
            {"name": "sandbox", "state": sandbox},
            {"name": "cli", "state": ended(0)},
        ]);
        assert_eq!(observed(init, ended(0)).await, (Some(0), None));
    }
}
