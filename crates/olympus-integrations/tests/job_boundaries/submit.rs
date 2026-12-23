//! What happens before and while a Job is created: grants, accounts, the operation key, lost
//! answers, quota and who sees which value.

use std::{
    io::Write,
    sync::{Arc, Mutex},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{DateTime, TimeDelta, Utc};
use olympus_app::{
    agent_jobs::{
        JobEnd,
        ports::{
            ClusterError, DeferReason, JobAdmin, JobAdminError, JobCluster, JobLedger, JobState,
            NewGrant, Reservation,
        },
    },
    execution::{Claim, StepEngine},
};
use olympus_domain::{
    agent_contract::TaskEnvelope,
    agent_jobs::AttemptOutcome,
    ids::{ProjectId, StepId},
    storage::claims::ClaimRef,
    workflow::{
        failure::FailureClass,
        roles::Role,
        step_result::{CommitOutcome, StepReceipt, StepResult},
    },
};
use olympus_testkit::{fixtures::insert_ready_steps, new_id};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    fake_cluster::{FakeCluster, Lost},
    support::{
        World, actor, claim_step, count_calls, describe, fixture, held, job_spec, position,
        request, run_while, settle, start, submitted,
    },
};

/// The run ends without the help of the cluster.
async fn alone(world: &World, claim: &Claim, grant: Uuid, envelope: &TaskEnvelope) -> JobEnd {
    let request = request(claim, grant, envelope);
    run_while(&world.runner(), &request, async {}).await
}

async fn assert_denied(
    world: &World,
    claim: &Claim,
    grant: Uuid,
    envelope: &TaskEnvelope,
    label: &str,
) {
    let end = alone(world, claim, grant, envelope).await;
    assert_eq!(describe(&end), format!("denied:{label}"));
    assert_eq!(
        end.step_result(),
        StepResult::Failed {
            class: FailureClass::Permanent,
            message: format!("agent job denied: {label}"),
        }
    );
    assert!(world.cluster.calls().is_empty(), "{label}");
    assert_eq!(
        world.count("SELECT count(*) FROM olympus.agent_job").await,
        0,
        "{label}"
    );
    let audits = world.audits("agent.job.denied").await;
    let ours: Vec<&Value> = audits.iter().filter(|a| a["reason"] == label).collect();
    let expected = json!({
        "schema_version": 1,
        "reason": label,
        "run_id": claim.run_id,
        "attempt_id": claim.attempt_id,
        "role": envelope.role,
    });
    assert_eq!(ours, [&expected]);
}

#[tokio::test]
async fn denied_requests_never_reach_the_cluster() {
    let world = World::bare().await;
    let [[claim, _], [other, _]] = &world.claims;
    // The second project never gets an account.
    let grant = world.open(claim.project_id, "main-0").await;
    let foreign = world.grant(world.new_grant(other.project_id)).await;
    let envelope = world.envelope(claim);
    let denied = |grant, envelope, label| {
        let world = &world;
        async move { assert_denied(world, claim, grant, envelope, label).await }
    };

    denied(new_id(), &envelope, "missing_grant").await;
    denied(foreign, &envelope, "cross_project").await;
    let theirs = world.envelope(other);
    denied(grant, &theirs, "envelope_mismatch").await;

    let elsewhere = NewGrant {
        namespace: "other-agents".to_owned(),
        ..world.new_grant(claim.project_id)
    };
    denied(world.grant(elsewhere).await, &envelope, "cross_namespace").await;

    let revoked = world.grant(world.new_grant(claim.project_id)).await;
    let was_active = world
        .admin()
        .revoke_grant(&actor(), claim.project_id, revoked)
        .await;
    assert!(was_active.expect("revoke"));
    denied(revoked, &envelope, "grant_revoked").await;

    let qa_only = NewGrant {
        roles: vec![Role::Qa],
        ..world.new_grant(claim.project_id)
    };
    denied(world.grant(qa_only).await, &envelope, "role_not_granted").await;

    let mut qa = world.envelope(claim);
    qa.role = Role::Qa;
    denied(grant, &qa, "no_egress_allowlist").await;

    let short = NewGrant {
        expires_at: start() + TimeDelta::seconds(10),
        ..world.new_grant(claim.project_id)
    };
    let short = world.grant(short).await;
    world.advance(11);
    denied(short, &envelope, "grant_expired").await;

    world.allow(other.project_id, Role::Developer).await;
    let without_account = world.envelope(other);
    assert_denied(&world, other, foreign, &without_account, "no_account").await;
}

#[tokio::test]
async fn lost_response_makes_no_second_job() {
    let (world, grants) = World::ready().await;
    for (index, lost) in [Lost::GatewayTimeout, Lost::Truncated]
        .into_iter()
        .enumerate()
    {
        let cluster = FakeCluster::start(world.clock.clone()).await;
        let claim = &world.claims[index][0];
        let envelope = world.envelope(claim);
        let request = request(claim, grants[index], &envelope);

        // The process that dies after the accepted create.
        cluster.lose_create(1, lost);
        {
            let ledger = world.ledger();
            let reserved = ledger.reserve(&actor(), &request, "olympus-agents").await;
            let row = held(reserved.expect("reserve"));
            let spec = job_spec(&row, claim, &envelope, start());
            let created = world.client_of(&cluster).create(&spec).await;
            assert!(
                matches!(created, Err(ClusterError::Unavailable(_))),
                "{lost:?}: {created:?}"
            );
            ledger
                .set_state(claim.attempt_id, JobState::Uncertain)
                .await
                .expect("record the uncertain create");
        }
        let (state, key): (String, String) = sqlx::query_as(
            "SELECT state, operation_key FROM olympus.agent_job WHERE attempt_id = $1",
        )
        .bind(claim.attempt_id.as_uuid())
        .fetch_one(&world.db.admin)
        .await
        .expect("read the row");
        assert_eq!(state, "uncertain");
        assert_eq!(key, format!("{}:{}:0:1", claim.run_id, claim.node_key));
        assert_eq!(cluster.jobs().len(), 1, "the create was accepted");
        assert!(cluster.secrets().is_empty());

        let runner = world.runner_of(&cluster);
        let end = run_while(&runner, &request, settle(&cluster, claim, "succeeded")).await;
        assert_eq!(describe(&end), "finished:succeeded", "{lost:?}");

        let calls = cluster.calls();
        for call in &calls {
            println!("{lost:?} {} {} {}", call.status, call.method, call.path);
        }
        assert_eq!(count_calls(&calls, "POST", "/jobs"), 1, "{lost:?}");
        assert_eq!(count_calls(&calls, "POST", "/secrets"), 1, "{lost:?}");
        let name = olympus_domain::agent_jobs::job_name(claim.attempt_id);
        let read = position(&calls, 0, |c| c.is("GET", &name));
        let created = position(&calls, read, |c| c.is("POST", "/jobs"));
        let reconciled = position(&calls, created, |c| c.is("GET", &name));
        position(&calls, reconciled, |c| c.is("POST", "/secrets"));
        assert_eq!(cluster.jobs().len(), 1);
        let secrets = cluster.secrets();
        assert_eq!(secrets.len(), 1);
        assert_eq!(
            secrets[0]["metadata"]["ownerReferences"][0]["uid"],
            cluster.jobs()[0]["metadata"]["uid"]
        );
        world.assert_finished(claim.attempt_id, "succeeded").await;
    }
}

#[tokio::test]
async fn unavailable_api_is_retried() {
    let (world, grants) = World::ready().await;
    for (index, lost) in [false, true].into_iter().enumerate() {
        let cluster = FakeCluster::start(world.clock.clone()).await;
        if lost {
            cluster.lose_create(1, Lost::GatewayTimeout);
        } else {
            cluster.fail("GET", "/jobs/", 503, 1);
        }
        let claim = &world.claims[index][0];
        let envelope = world.envelope(claim);
        let end = run_while(
            &world.runner_of(&cluster),
            &request(claim, grants[index], &envelope),
            settle(&cluster, claim, "succeeded"),
        )
        .await;
        assert_eq!(describe(&end), "finished:succeeded", "lost: {lost}");
        assert_eq!(
            count_calls(&cluster.calls(), "POST", "/jobs"),
            1,
            "lost: {lost}"
        );
        assert_eq!(cluster.jobs().len(), 1);
        world.assert_finished(claim.attempt_id, "succeeded").await;
    }
}

#[tokio::test]
async fn credential_reaches_only_the_assigned_job() {
    let (world, grants) = World::ready().await;
    let [[first, _], [second, _]] = &world.claims;
    let envelopes = [world.envelope(first), world.envelope(second)];
    let runner = world.runner();
    let requests = [
        request(first, grants[0], &envelopes[0]),
        request(second, grants[1], &envelopes[1]),
    ];
    let ends = tokio::join!(
        run_while(
            &runner,
            &requests[0],
            settle(&world.cluster, first, "succeeded")
        ),
        run_while(
            &runner,
            &requests[1],
            settle(&world.cluster, second, "succeeded")
        ),
    );
    assert_eq!(describe(&ends.0), "finished:succeeded");
    assert_eq!(describe(&ends.1), "finished:succeeded");

    let refs = ["olympus-provider-main-0", "olympus-provider-main-1"];
    let jobs = world.cluster.jobs();
    assert_eq!(jobs.len(), 2);
    for (index, claim) in [first, second].into_iter().enumerate() {
        let name = olympus_domain::agent_jobs::job_name(claim.attempt_id);
        let job = jobs
            .iter()
            .find(|job| job["metadata"]["name"] == name.as_str())
            .expect("the Job of the claim");
        let volumes = job["spec"]["template"]["spec"]["volumes"].as_array();
        let mounted: Vec<&str> = volumes
            .expect("volumes")
            .iter()
            .filter_map(|volume| volume["secret"]["secretName"].as_str())
            .filter(|name| name.starts_with("olympus-provider-"))
            .collect();
        assert_eq!(mounted, [refs[index]]);
        let all = job.to_string();
        assert_eq!(all.matches(refs[index]).count(), 1, "named in one volume");
        assert!(!all.contains(refs[1 - index]));
    }

    // Nothing reads or writes a provider Secret; the only verb is the create of an attempt one.
    assert_eq!(fixture("boundary.json")["secret_verbs"], json!(["create"]));
    let calls = world.cluster.calls();
    let secret_calls: Vec<_> = calls
        .iter()
        .filter(|call| call.path.contains("/secrets"))
        .collect();
    assert_eq!(secret_calls.len(), 2);
    for call in secret_calls {
        assert!(call.is("POST", "/secrets"), "{} {}", call.method, call.path);
        let body: Value = serde_json::from_str(&call.body).expect("a Secret");
        let name = body["metadata"]["name"].as_str().expect("a name");
        assert!(name.starts_with("olympus-attempt-"), "{name}");
        assert!(!call.body.contains("olympus-provider-"));
    }
    assert!(!calls.iter().any(|c| c.path.contains("olympus-provider-")));
}

#[tokio::test]
async fn secret_values_stay_out_of_errors() {
    let (world, grants) = World::ready().await;
    let claim = &world.claims[0][0];
    let envelope = world.envelope(claim);
    let reserved = world
        .ledger()
        .reserve(
            &actor(),
            &request(claim, grants[0], &envelope),
            "olympus-agents",
        )
        .await;
    let row = held(reserved.expect("reserve"));
    let spec = job_spec(&row, claim, &envelope, start());
    world.cluster.fail("POST", "/secrets", 422, 1);

    let error = world
        .client()
        .create(&spec)
        .await
        .expect_err("the Secret is refused");
    let told = format!("{error} {error:?}");
    match error {
        ClusterError::Rejected { status, reason } => {
            assert_eq!(status, 422);
            assert_eq!(reason, "Invalid");
        }
        other => panic!("a 422 is a rejection, got {other}"),
    }
    assert!(!told.contains(&spec.token), "{told}");
    assert!(!told.contains(&STANDARD.encode(&spec.token)), "{told}");
}

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Captured {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().expect("log lock")).into_owned()
    }
}

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("log lock").extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn job_runner_logs_hold_no_token() {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    // The test runtime has one thread, so this covers the runner and its adapters.
    let _guard = tracing::subscriber::set_default(subscriber);

    let (world, grants) = World::ready().await;
    let [[ok, unavailable], [rejected, _]] = &world.claims;
    let cluster = &world.cluster;
    let runner = world.runner();

    // An answer to `observe` is lost on the way to success.
    cluster.fail("GET", "/pods", 500, 1);
    let envelope = world.envelope(ok);
    let request_ok = request(ok, grants[0], &envelope);
    let end = run_while(&runner, &request_ok, settle(cluster, ok, "succeeded")).await;
    assert_eq!(describe(&end), "finished:succeeded");

    cluster.fail("POST", "/secrets", 422, 1);
    let envelope = world.envelope(rejected);
    let end = alone(&world, rejected, grants[1], &envelope).await;
    assert_eq!(describe(&end), "finished:rejected");
    world.assert_finished(rejected.attempt_id, "rejected").await;

    cluster.fail("POST", "/secrets", 503, 3);
    let envelope = world.envelope(unavailable);
    let end = alone(&world, unavailable, grants[0], &envelope).await;
    assert_eq!(describe(&end), "finished:cluster_unavailable");
    world
        .assert_finished(unavailable.attempt_id, "cluster_unavailable")
        .await;
    assert_eq!(cluster.jobs().len(), 1, "only the finished Job is left");

    let text = captured.text();
    assert!(
        text.contains("olympus_app::agent_jobs") || text.contains("olympus_integrations::"),
        "the runs are logged"
    );
    let posted: Vec<String> = cluster
        .calls()
        .iter()
        .filter(|call| call.is("POST", "/secrets"))
        .map(|call| {
            let body: Value = serde_json::from_str(&call.body).expect("a Secret");
            body["data"]["token"].as_str().expect("a token").to_owned()
        })
        .collect();
    assert_eq!(posted.len(), 5);
    for encoded in posted {
        let token = STANDARD.decode(&encoded).expect("base64");
        let token = String::from_utf8(token).expect("a text token");
        assert!(token.starts_with("v1."), "an agent token");
        assert!(!text.contains(&encoded));
        assert!(!text.contains(&token));
    }
}

#[tokio::test]
async fn quota_defers_without_using_an_attempt() {
    let (world, grants) = World::ready().await;
    world.cluster.refuse_jobs_over(0);
    let claim = &world.claims[0][0];
    let end = alone(&world, claim, grants[0], &world.envelope(claim)).await;
    assert!(matches!(end, JobEnd::Deferred(DeferReason::ClusterQuota)));
    assert!(world.cluster.jobs().is_empty());

    let step: (String, DateTime<Utc>, i32, bool) = sqlx::query_as(
        "SELECT status::text, available_at, max_attempts, \
         lease_owner IS NULL AND lease_expires_at IS NULL FROM olympus.step WHERE id = $1",
    )
    .bind(claim.step_id.as_uuid())
    .fetch_one(&world.db.admin)
    .await
    .expect("read the step");
    let available = start() + TimeDelta::seconds(60);
    assert_eq!(step, ("ready".to_owned(), available, 4, true));
    let attempt: (String, Option<DateTime<Utc>>) =
        sqlx::query_as("SELECT status::text, finished_at FROM olympus.attempt WHERE id = $1")
            .bind(claim.attempt_id.as_uuid())
            .fetch_one(&world.db.admin)
            .await
            .expect("read the attempt");
    assert_eq!(attempt, ("abandoned".to_owned(), Some(start())));
    let history: Vec<(String, String, Option<String>, Value)> = sqlx::query_as(
        "SELECT from_status, to_status, cause, payload FROM olympus.execution_history \
         WHERE step_id = $1 AND event_name = 'workflow.step.deferred'",
    )
    .bind(claim.step_id.as_uuid())
    .fetch_all(&world.db.admin)
    .await
    .expect("read the history");
    assert_eq!(
        history,
        [(
            "claimed".to_owned(),
            "ready".to_owned(),
            Some("cluster_quota".to_owned()),
            json!({"schema_version": 1, "delay_ms": 60_000}),
        )]
    );
    let open = "SELECT count(*) FROM olympus.agent_job WHERE state <> 'finished'";
    assert_eq!(world.count(open).await, 0);

    let result = end.step_result();
    assert_eq!(
        result,
        StepResult::Failed {
            class: FailureClass::Transient,
            message: "agent job deferred: cluster_quota".to_owned(),
        }
    );
    let committed = world
        .execution()
        .commit_result(&actor(), receipt(claim, result))
        .await
        .expect("commit");
    assert!(matches!(committed, CommitOutcome::Stale), "{committed:?}");
}

/// What the dispatcher commits.
pub fn receipt(claim: &Claim, result: StepResult) -> StepReceipt {
    StepReceipt {
        claim: ClaimRef {
            step_id: claim.step_id,
            fencing_token: claim.fencing_token,
        },
        result,
        artifacts: Vec::new(),
        detail: json!({}),
    }
}

/// A project with one account, one grant and two claimed steps.
struct Pair {
    grant: Uuid,
    claims: [Claim; 2],
}

/// The index of the one claim that got the account.
fn winner(results: [Reservation; 2]) -> usize {
    match results {
        [Reservation::Held(_), Reservation::NoCapacity] => 0,
        [Reservation::NoCapacity, Reservation::Held(_)] => 1,
        [first, second] => {
            let name = |r: &Reservation| match r {
                Reservation::Held(_) => "Held",
                Reservation::Previous(_) => "Previous",
                Reservation::NoCapacity => "NoCapacity",
                Reservation::QuotaParked(_) => "QuotaParked",
                Reservation::AccountExpired => "AccountExpired",
                Reservation::Denied(_) => "Denied",
                Reservation::LeaseLost => "LeaseLost",
            };
            panic!("{} and {}", name(&first), name(&second));
        }
    }
}

#[tokio::test]
async fn one_job_per_account() {
    let world = World::bare().await;
    let mut pairs = Vec::new();
    for index in 0..20 {
        let steps = insert_ready_steps(&world.db, 2, start()).await;
        let claims = [
            claim_step(&world.db, &world.clock, steps[0]).await,
            claim_step(&world.db, &world.clock, steps[1]).await,
        ];
        let grant = world
            .open(claims[0].project_id, &format!("pair-{index}"))
            .await;
        pairs.push(Pair { grant, claims });
    }

    let ledger = world.ledger();
    let mut winners = Vec::new();
    for pair in &pairs {
        let envelopes = pair.claims.each_ref().map(|claim| world.envelope(claim));
        let first = request(&pair.claims[0], pair.grant, &envelopes[0]);
        let second = request(&pair.claims[1], pair.grant, &envelopes[1]);
        let actor = actor();
        let (a, b) = tokio::join!(
            ledger.reserve(&actor, &first, "olympus-agents"),
            ledger.reserve(&actor, &second, "olympus-agents"),
        );
        let won = winner([a.expect("reserve"), b.expect("reserve")]);
        let loser = &pair.claims[1 - won];
        let end = alone(&world, loser, pair.grant, &envelopes[1 - won]).await;
        assert!(
            matches!(end, JobEnd::Deferred(DeferReason::AccountAtCapacity)),
            "{}",
            describe(&end)
        );
        winners.push(won);
    }
    assert!(
        world.cluster.calls().is_empty(),
        "no Job without an account"
    );

    let pair = &pairs[0];
    ledger
        .finish(
            &actor(),
            pair.claims[winners[0]].attempt_id,
            &AttemptOutcome::Succeeded,
        )
        .await
        .expect("finish the winner");
    world.advance(61);
    let loser: StepId = pair.claims[1 - winners[0]].step_id;
    let again = claim_step(&world.db, &world.clock, loser).await;
    assert_eq!(again.attempt_no, 2);
    let envelope = world.envelope(&again);
    let reserved = ledger
        .reserve(
            &actor(),
            &request(&again, pair.grant, &envelope),
            "olympus-agents",
        )
        .await;
    held(reserved.expect("reserve"));

    let project = world.claims[0][0].project_id;
    let code = |result: Result<Uuid, sqlx::Error>| {
        let error = result.expect_err("the table refuses it");
        let database = error.as_database_error().expect("a database error");
        database.code().expect("a SQLSTATE").into_owned()
    };
    let two = world.insert_account(project, "two", "olympus-provider-two", 2);
    assert_eq!(code(two.await), "23514", "one Job at a time");
    let taken = world.insert_account(project, "taken", "olympus-provider-pair-0", 1);
    assert_eq!(code(taken.await), "23505", "one account per Secret");
}

#[tokio::test]
async fn allowlist_revisions_per_role() {
    let (world, grants) = World::ready().await;
    let claim = &world.claims[0][0];
    let project = claim.project_id;
    // `ready` published revision 1 for the developer of each project.
    assert_eq!(world.allow(project, Role::Developer).await, 2);
    assert_eq!(world.allow(project, Role::Qa).await, 1);

    let admin = world.admin();
    let hosts = |list: &[&str]| list.iter().map(|h| (*h).to_owned()).collect::<Vec<_>>();
    for refused in [
        hosts(&["*"]),
        hosts(&["a..b"]),
        hosts(&["10.0.0.1"]),
        hosts(&["a.example:443"]),
        hosts(&["API.example.com"]),
        hosts(&["a.example", "b.example", "a.example"]),
        hosts(&[]),
        (0..101).map(|n| format!("h{n}.example")).collect(),
    ] {
        let label = format!("{:?}", refused.first());
        let result = admin
            .publish_allowlist(&actor(), project, Role::Developer, refused)
            .await;
        assert!(
            matches!(result, Err(JobAdminError::Invalid("hosts"))),
            "{label}: {result:?}"
        );
    }
    let rows = "SELECT count(*) FROM olympus.egress_allowlist_revision";
    assert_eq!(world.count(rows).await, 4);
    let audits = world.audits("agent.egress_allowlist.published").await;
    assert_eq!(audits.len(), 4);
    assert!(audits.iter().all(|a| a["schema_version"] == 1));

    let envelope = world.envelope(claim);
    let end = run_while(
        &world.runner(),
        &request(claim, grants[0], &envelope),
        settle(&world.cluster, claim, "succeeded"),
    )
    .await;
    assert_eq!(describe(&end), "finished:succeeded");
    let job = &world.cluster.jobs()[0];
    assert_eq!(
        job["metadata"]["annotations"]["olympus.dev/egress-allowlist-revision"],
        "2"
    );
    let used: i32 =
        sqlx::query_scalar("SELECT egress_revision FROM olympus.agent_job WHERE attempt_id = $1")
            .bind(claim.attempt_id.as_uuid())
            .fetch_one(&world.db.admin)
            .await
            .expect("read the revision");
    assert_eq!(used, 2);
}

#[tokio::test]
async fn grant_lifecycle() {
    let world = World::bare().await;
    let project = world.claims[0][0].project_id;
    let other = world.claims[1][0].project_id;
    let ledger = world.ledger();
    let admin = world.admin();
    let current = |project: ProjectId| {
        let ledger = ledger.clone();
        async move { ledger.current_grant(project).await.expect("current grant") }
    };
    assert_eq!(current(project).await, None);

    let grant = world.grant(world.new_grant(project)).await;
    assert_eq!(current(project).await, Some(grant));
    assert_eq!(current(other).await, None);
    let revoke = |project, grant| {
        let admin = &admin;
        async move {
            let revoked = admin.revoke_grant(&actor(), project, grant).await;
            revoked.expect("revoke")
        }
    };
    assert!(!revoke(other, grant).await, "another project's grant");
    assert_eq!(current(project).await, Some(grant));
    assert!(revoke(project, grant).await);
    assert!(!revoke(project, grant).await, "already revoked");
    assert_eq!(current(project).await, None);

    let invalid = [
        (
            "expires_at",
            NewGrant {
                expires_at: start(),
                ..world.new_grant(project)
            },
        ),
        (
            "roles",
            NewGrant {
                roles: Vec::new(),
                ..world.new_grant(project)
            },
        ),
        (
            "roles",
            NewGrant {
                roles: vec![Role::Qa, Role::Qa],
                ..world.new_grant(project)
            },
        ),
        (
            "namespace",
            NewGrant {
                namespace: "Olympus_Agents".to_owned(),
                ..world.new_grant(project)
            },
        ),
    ];
    for (field, new) in invalid {
        let result = admin.issue_grant(&actor(), new).await;
        assert!(
            matches!(result, Err(JobAdminError::Invalid(name)) if name == field),
            "{field}: {result:?}"
        );
    }
    assert_eq!(world.audits("agent.grant.issued").await.len(), 1);
    assert_eq!(world.audits("agent.grant.revoked").await.len(), 1);

    // The newest active grant is the current one, until it expires.
    let long = NewGrant {
        expires_at: start() + TimeDelta::hours(5),
        ..world.new_grant(project)
    };
    let long = world.grant(long).await;
    world.advance(1);
    let short = world.grant(world.new_grant(project)).await;
    assert_eq!(current(project).await, Some(short));
    world.advance(3_600);
    assert_eq!(current(project).await, Some(long));
}

#[tokio::test]
async fn other_tokens_are_refused() {
    let (world, grants) = World::ready().await;
    let claim = &world.claims[0][0];
    let envelope = world.envelope(claim);
    let reserved = world
        .ledger()
        .reserve(
            &actor(),
            &request(claim, grants[0], &envelope),
            "olympus-agents",
        )
        .await;
    let row = held(reserved.expect("reserve"));
    let spec = job_spec(&row, claim, &envelope, start());

    let dir = tempfile::TempDir::new().expect("token directory");
    let connection = world.cluster.connection(dir.path());
    let token_file = connection.token_file.clone();
    std::fs::write(&token_file, "fake-ambient-token").expect("another token");
    let client = olympus_integrations::kubernetes::KubeJobCluster::new(
        connection,
        crate::support::settings(),
    )
    .expect("a cluster client");
    let errors = [
        ("create", client.create(&spec).await.err()),
        ("observe", client.observe(&row.job_name).await.err()),
        ("delete", client.delete(&row.job_name).await.err()),
        ("job_names", client.job_names().await.err()),
    ];
    for (method, error) in errors {
        assert!(
            matches!(error, Some(ClusterError::Rejected { status: 403, .. })),
            "{method}: {error:?}"
        );
    }
    assert!(world.cluster.jobs().is_empty());
    assert!(world.cluster.secrets().is_empty());

    // The token file is read for every request.
    world.cluster.connection(dir.path());
    client.create(&spec).await.expect("the right token");
    client.create(&spec).await.expect("a repeated create");
    assert_eq!(
        world.cluster.job_names(),
        [submitted(&world.cluster, claim).await]
    );
}

/// A 409 without `AlreadyExists` on a create says nothing about the object, so the create is
/// tried again.
async fn check_conflict(path: &str) {
    let (world, grants) = World::ready().await;
    let claim = &world.claims[0][0];
    let envelope = world.envelope(claim);
    let reserved = world
        .ledger()
        .reserve(
            &actor(),
            &request(claim, grants[0], &envelope),
            "olympus-agents",
        )
        .await;
    let row = held(reserved.expect("reserve"));
    let spec = job_spec(&row, claim, &envelope, start());
    let (cluster, client) = (&world.cluster, world.client());

    cluster.fail("POST", path, 409, 1);
    let conflict = client.create(&spec).await;
    assert!(
        matches!(conflict, Err(ClusterError::Unavailable(_))),
        "{path}: {conflict:?}"
    );
    let calls = cluster.calls();
    let last = calls.last().expect("a call");
    assert!(
        last.is("POST", path) && last.status == 409,
        "the conflict ends the try, got {last:?}"
    );

    client.create(&spec).await.expect("the next try");
    assert_eq!(cluster.jobs().len(), 1);
    assert_eq!(cluster.secrets().len(), 1);

    // `AlreadyExists` still means that an earlier create arrived.
    cluster.fail("GET", "/jobs/", 404, 1);
    client.create(&spec).await.expect("both exist");
    let statuses: Vec<u16> = cluster
        .calls()
        .iter()
        .rev()
        .take(4)
        .map(|c| c.status)
        .collect();
    assert_eq!(statuses, [409, 200, 409, 404]);
    assert_eq!(cluster.jobs().len(), 1);
    assert_eq!(cluster.secrets().len(), 1);
}

#[tokio::test]
async fn a_conflict_on_the_job_is_unavailable() {
    check_conflict("/jobs").await;
}

#[tokio::test]
async fn a_conflict_on_the_attempt_secret_is_unavailable() {
    check_conflict("/secrets").await;
}
