//! The pull request record: from the calls, from verified webhooks and from reconciliation.

use std::sync::Arc;

use axum::http::StatusCode;
use chrono::{DateTime, TimeDelta, Utc};
use olympus_app::tools::{PullRequestReconciler, RECONCILE_EVERY, ReconcileReport};
use olympus_domain::tools::OperationRole;
use olympus_postgres::tools::PgPullRequests;
use olympus_testkit::{
    github::{Endpoint, sign},
    new_id,
};
use serde_json::{Value, json};

use crate::support::{REPO, WEBHOOK_SECRET, World, deliver, start, webhook_fixture};

const UPDATED: &str = "tool.pull_request.updated";
const FIXTURE_HEAD_REF: &str = "olympus/fixture-1-00000000-developer";

#[tokio::test]
async fn pull_request_is_recorded() {
    let world = World::new().await;
    let developer = OperationRole::Developer;
    let head = world.work(developer, &[("src/a.rs", "// a\n")]).await;
    let grant = world.grant(developer).await;
    world.push(&grant, "d-push", &head).await;
    let result = world.open(&grant, "d-open").await;

    let url = world.github.pull_requests(REPO)[0]["html_url"]
        .as_str()
        .expect("a URL")
        .to_owned();
    assert_eq!(result, json!({"number": 7, "url": url}));
    let row = world.pull_row(7).await;
    assert_eq!(row.role, "developer");
    assert_eq!(row.repository, REPO);
    assert_eq!(row.url, url);
    assert_eq!(row.head_ref, world.branch(developer));
    assert_eq!(row.base_ref, "main");
    assert_eq!(row.head_sha, head);
    assert_eq!(
        (
            row.state.as_str(),
            row.check_state.as_str(),
            row.review_state.as_str()
        ),
        ("open", "none", "none")
    );
    assert!(row.flagged_paths.is_empty());
    assert_eq!(row.flagged_head_sha, head);
    assert!(
        row.reconcile_after.is_some_and(|at| at <= world.now()),
        "due"
    );

    let qa_head = world
        .work(OperationRole::Qa, &[("tests/acceptance/a.rs", "// qa\n")])
        .await;
    let qa = world.grant(OperationRole::Qa).await;
    world.push(&qa, "q-push", &qa_head).await;
    world.open(&qa, "q-open").await;
    let composed = world.compose(&head, &qa_head);
    let integration = world.grant(OperationRole::Integration).await;
    world.push(&integration, "i-push", &composed).await;
    world.open(&integration, "i-open").await;
    let rows = world.pull_rows().await;
    let roles: Vec<(&str, i32)> = rows.iter().map(|r| (r.role.as_str(), r.number)).collect();
    assert_eq!(roles, [("developer", 7), ("qa", 8), ("integration", 9)]);
    // One integration pull request per run.
    let second = sqlx::query(
        "INSERT INTO olympus.pull_request (id, project_id, run_id, role, repository, number, url, \
         head_ref, base_ref, head_sha, state, check_state, review_state, flagged_paths, \
         flagged_head_sha, provider_updated_at, created_at, updated_at) \
         SELECT $1, project_id, run_id, role, repository, 100, url, head_ref, base_ref, \
         head_sha, state, check_state, review_state, flagged_paths, flagged_head_sha, \
         provider_updated_at, created_at, updated_at FROM olympus.pull_request \
         WHERE role = 'integration'",
    )
    .bind(new_id())
    .execute(&world.db.admin)
    .await;
    assert!(second.is_err());
    let opened = world.history("delivery.pull_request.opened").await;
    assert_eq!(opened.len(), 3);
    let payload = &opened[0].1;
    assert_eq!(payload["schema_version"], 1);
    assert_eq!(payload["number"], 7);
    assert_eq!(payload["role"], "developer");
    assert!(payload["pull_request_id"].is_string());

    let next = world.work(developer, &[("src/b.rs", "// b\n")]).await;
    world.push(&grant, "d-push-2", &next).await;
    let row = world.pull_row(7).await;
    assert_eq!(row.head_sha, next);
    assert_eq!(row.flagged_head_sha, next);
    assert_eq!(row.check_state, "pending");
    assert_eq!(row.reconcile_after, Some(world.now()));
}

#[derive(Debug, Clone, PartialEq)]
struct Stored {
    head_sha: String,
    state: String,
    check_state: String,
    review_state: String,
    protected_flagged: bool,
    flagged_paths: Vec<String>,
    reconcile_after: Option<DateTime<Utc>>,
}

fn later() -> DateTime<Utc> {
    start() + TimeDelta::seconds(300)
}

fn initial() -> Stored {
    Stored {
        head_sha: "b".repeat(40),
        state: "open".to_owned(),
        check_state: "pending".to_owned(),
        review_state: "none".to_owned(),
        protected_flagged: false,
        flagged_paths: Vec::new(),
        reconcile_after: Some(later()),
    }
}

/// The only pull request row, as the card states it before each delivery.
async fn fresh_row(world: &World) {
    sqlx::query("DELETE FROM olympus.pull_request")
        .execute(&world.db.admin)
        .await
        .expect("clear the pull requests");
    let observed: DateTime<Utc> = "2026-12-14T09:00:00Z".parse().expect("instant");
    sqlx::query(
        "INSERT INTO olympus.pull_request (id, project_id, run_id, role, repository, number, url, \
         head_ref, base_ref, head_sha, state, check_state, review_state, flagged_paths, \
         flagged_head_sha, provider_updated_at, reconcile_after, created_at, updated_at) \
         VALUES ($1, $2, $3, 'developer', 'acme/widgets', 7, 'https://example.invalid/7', $4, \
         'main', $5, 'open', 'pending', 'none', '{}', $5, $6, $7, $8, $8)",
    )
    .bind(new_id())
    .bind(world.developer.project_id.as_uuid())
    .bind(world.developer.run_id.as_uuid())
    .bind(FIXTURE_HEAD_REF)
    .bind("b".repeat(40))
    .bind(observed)
    .bind(later())
    .bind(start())
    .execute(&world.db.admin)
    .await
    .expect("insert the fixture row");
}

async fn stored(world: &World) -> Stored {
    let row = world.pull_row(7).await;
    Stored {
        head_sha: row.head_sha,
        state: row.state,
        check_state: row.check_state,
        review_state: row.review_state,
        protected_flagged: row.protected_flagged,
        flagged_paths: row.flagged_paths,
        reconcile_after: row.reconcile_after,
    }
}

async fn send(
    router: &axum::Router,
    event: &str,
    delivery: &str,
    body: Vec<u8>,
) -> (StatusCode, Value) {
    let signature = sign(WEBHOOK_SECRET, &body);
    deliver(router, event, delivery, &signature, body).await
}

#[tokio::test]
async fn webhooks_update_the_record() {
    let world = World::new().await;
    let router = world.webhook_router();
    // Deliveries arrive now; a due row has `reconcile_after` at this instant.
    let due = |row: Stored| Stored {
        reconcile_after: Some(start()),
        ..row
    };
    let synchronized = due(Stored {
        head_sha: "c".repeat(40),
        protected_flagged: true,
        ..initial()
    });
    let changed = |state: &str| {
        due(Stored {
            state: state.to_owned(),
            ..initial()
        })
    };
    let failed = due(Stored {
        check_state: "failure".to_owned(),
        ..initial()
    });
    let requested = due(Stored {
        review_state: "changes_requested".to_owned(),
        ..initial()
    });
    // Case, event header, row after it and the column that changed.
    let cases: [(&str, &str, Stored, Option<&str>); 12] = [
        (
            "synchronize",
            "pull_request",
            synchronized,
            Some("head_sha"),
        ),
        ("synchronize_late", "pull_request", due(initial()), None),
        ("closed", "pull_request", changed("closed"), Some("state")),
        ("merged", "pull_request", changed("merged"), Some("state")),
        (
            "review_approved",
            "pull_request_review",
            due(initial()),
            None,
        ),
        (
            "review_changes",
            "pull_request_review",
            requested,
            Some("review_state"),
        ),
        (
            "suite_failure",
            "check_suite",
            failed.clone(),
            Some("check_state"),
        ),
        ("suite_success", "check_suite", due(initial()), None),
        ("suite_stale", "check_suite", initial(), None),
        ("run_failure", "workflow_run", failed, Some("check_state")),
        ("other_number", "pull_request", initial(), None),
        ("ping", "ping", initial(), None),
    ];
    for (case, event, expected, column) in cases {
        fresh_row(&world).await;
        let before = world.history(UPDATED).await.len();
        let (status, body) = send(&router, event, case, webhook_fixture(case)).await;
        assert_eq!(status, StatusCode::ACCEPTED, "{case}");
        assert_eq!(body["status"], "accepted", "{case}");
        assert_eq!(stored(&world).await, expected, "{case}");
        let history = world.history(UPDATED).await;
        match column {
            Some(column) => {
                assert_eq!(history.len(), before + 1, "{case}: one history row");
                let (actor, payload) = &history[before];
                assert_eq!(actor, "machine:github-webhook", "{case}");
                assert_eq!(payload["schema_version"], 1, "{case}");
                assert_eq!(payload["source"], "webhook", "{case}");
                assert!(payload["pull_request_id"].is_string(), "{case}");
                let fields = payload["fields"].as_array().expect("fields");
                assert!(fields.contains(&json!(column)), "{case}: {fields:?}");
                let names: Vec<&str> = fields.iter().filter_map(Value::as_str).collect();
                assert!(names.is_sorted(), "{case}: {names:?}");
            }
            None => assert_eq!(history.len(), before, "{case}: no history row"),
        }
    }

    // A repeated delivery id changes nothing.
    fresh_row(&world).await;
    let (status, body) = send(&router, "pull_request", "merged", webhook_fixture("merged")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "duplicate");
    assert_eq!(stored(&world).await, initial());

    let (status, body) = send(&router, "pull_request", "not-json", b"not json".to_vec()).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(body["status"], "accepted");
    assert_eq!(stored(&world).await, initial());
}

#[tokio::test]
async fn forged_webhook_changes_nothing() {
    let world = World::new().await;
    let router = world.webhook_router();
    fresh_row(&world).await;
    let body = webhook_fixture("merged");
    let mut tampered = body.clone();
    let at = tampered
        .iter()
        .position(|&byte| byte == b'7')
        .expect("a byte to change");
    tampered[at] = b'8';
    let forged = [
        ("other-secret", sign("another-secret", &body), body.clone()),
        ("one-byte", sign(WEBHOOK_SECRET, &body), tampered),
    ];
    for (delivery, signature, body) in forged {
        let (status, answer) = deliver(&router, "pull_request", delivery, &signature, body).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{delivery}");
        assert_eq!(answer["error"]["code"], "invalid_signature", "{delivery}");
        assert_eq!(stored(&world).await, initial(), "{delivery}");
    }
    assert_eq!(
        world
            .count("SELECT count(*) FROM olympus.webhook_delivery")
            .await,
        0
    );
}

fn reconciler(world: &World) -> PullRequestReconciler {
    let records = Arc::new(PgPullRequests::new(
        world.db.app.clone(),
        world.clock.clone(),
    ));
    PullRequestReconciler::new(
        records,
        world.client(),
        world.clock.clone(),
        RECONCILE_EVERY,
    )
}

fn report(checked: usize, changed: usize, failures: usize) -> ReconcileReport {
    ReconcileReport {
        checked,
        changed,
        failures,
    }
}

#[tokio::test]
async fn missed_webhook_is_repaired() {
    assert_eq!(RECONCILE_EVERY, TimeDelta::seconds(300));
    let world = World::new().await;
    let developer = OperationRole::Developer;
    let head = world.work(developer, &[("src/a.rs", "// a\n")]).await;
    let grant = world.grant(developer).await;
    world.push(&grant, "d-push", &head).await;
    world.open(&grant, "d-open").await;
    let reconciler = reconciler(&world);
    let pass = async || reconciler.pass(10).await.expect("a pass");

    let first = pass().await;
    assert_eq!((first.checked, first.failures), (1, 0));
    assert_eq!(
        world.pull_row(7).await.reconcile_after,
        Some(world.now() + RECONCILE_EVERY)
    );

    // GitHub changes and sends nothing.
    world.github.merge(REPO, 7);
    world
        .github
        .set_check_runs(REPO, &head, &[("completed", Some("success"))]);
    world.github.add_review(REPO, 7, "lead", "APPROVED");
    world.advance(299);
    assert_eq!(pass().await, report(0, 0, 0));
    world.advance(1);
    let tokens = world.github.token_requests().len();
    assert_eq!(pass().await, report(1, 1, 0));
    assert_eq!(
        world.github.token_requests()[tokens..],
        [json!({"repositories": ["widgets"],
                "permissions": {"checks": "read", "pull_requests": "read"}})]
    );
    let row = world.pull_row(7).await;
    assert_eq!(
        (
            row.state.as_str(),
            row.check_state.as_str(),
            row.review_state.as_str()
        ),
        ("merged", "success", "approved")
    );
    assert_eq!(row.reconcile_after, None);
    let history = world.history(UPDATED).await;
    let last = &history.last().expect("a history row").1;
    assert_eq!(last["source"], "reconciliation");
    for column in ["check_state", "review_state", "state"] {
        assert!(
            last["fields"]
                .as_array()
                .expect("fields")
                .contains(&json!(column)),
            "{column}"
        );
    }
    world.advance(300);
    assert_eq!(pass().await, report(0, 0, 0));

    // A webhook makes a merged pull request due once more.
    world.renew_leases().await;
    let qa_head = world
        .work(OperationRole::Qa, &[("tests/acceptance/a.rs", "// qa\n")])
        .await;
    let qa = world
        .grant_for(OperationRole::Qa, TimeDelta::hours(1))
        .await;
    world.push(&qa, "q-push", &qa_head).await;
    world.open(&qa, "q-open").await;
    assert_eq!(pass().await.checked, 1);
    world.github.merge(REPO, 8);
    let mut payload: Value =
        serde_json::from_slice(&webhook_fixture("merged")).expect("fixture JSON");
    payload["pull_request"]["number"] = json!(8);
    payload["pull_request"]["head"]["sha"] = json!(qa_head);
    payload["pull_request"]["updated_at"] = json!(world.now());
    let body = serde_json::to_vec(&payload).expect("serialize");
    let (status, _) = send(&world.webhook_router(), "pull_request", "merged-8", body).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let row = world.pull_row(8).await;
    assert_eq!(row.state, "merged");
    assert_eq!(row.reconcile_after, Some(world.now()));
    assert_eq!(pass().await.checked, 1);
    assert_eq!(world.pull_row(8).await.reconcile_after, None);
    world.advance(300);
    assert_eq!(pass().await, report(0, 0, 0));

    // A failed read postpones the row.
    world.renew_leases().await;
    let composed = world.compose(&head, &qa_head);
    let integration = world.grant(OperationRole::Integration).await;
    world.push(&integration, "i-push", &composed).await;
    world.open(&integration, "i-open").await;
    let before = world.pull_row(9).await;
    world.github.fail_next(Endpoint::PrRead, 500);
    assert_eq!(pass().await, report(1, 0, 1));
    let after = world.pull_row(9).await;
    assert_eq!(after.reconcile_after, Some(world.now() + RECONCILE_EVERY));
    let unchanged = |mut row: crate::support::PrRow| {
        row.reconcile_after = None;
        row
    };
    assert_eq!(unchanged(after), unchanged(before));
}
