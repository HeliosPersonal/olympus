//! Who may run an operation: grants, denials, replays and the state of the target.

use chrono::TimeDelta;
use olympus_app::{
    execution::Claim,
    tools::{CallEnd, GrantError, ProtectError, Submission, ToolLedger},
};
use olympus_domain::{
    domain::actor::Actor,
    ids::MemberId,
    tools::{Operation, OperationRole, ToolDenied, ToolRequest, role_operations},
};
use olympus_testkit::{fixtures::insert_ready_steps, github::Endpoint, new_id};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{OTHER_REPO, PATTERNS, REPO, World, actor, claim_step, end_id, start};

const DENIED_EVENT: &str = "tool.operation.denied";
const SENTINEL: &str = "SENTINEL-SECRET-7f3a";

fn push(head: &str) -> Operation {
    Operation::GitPush {
        head_sha: head.to_owned(),
    }
}

fn pr_open(title: &str, body: &str) -> Operation {
    Operation::PrOpen {
        base: "main".to_owned(),
        title: title.to_owned(),
        body: body.to_owned(),
    }
}

async fn calls_stored(world: &World) -> i64 {
    world.count("SELECT count(*) FROM olympus.tool_call").await
}

#[tokio::test]
async fn denials_make_zero_provider_calls() {
    let world = World::new().await;
    let head = world
        .work(OperationRole::Developer, &[("src/a.rs", "// a\n")])
        .await;
    let grant = world.grant(OperationRole::Developer).await;
    let qa_grant = world.grant(OperationRole::Qa).await;
    let ledger = world.ledger();
    let foreign_grant = ledger
        .issue_grant(
            &actor(),
            &world.foreign,
            OperationRole::Developer,
            REPO,
            TimeDelta::hours(1),
        )
        .await
        .expect("a grant of the second project");
    let good = world.request(&grant, "r-good", push(&head));
    let with = |change: &dyn Fn(&mut ToolRequest)| {
        let mut request = good.clone();
        change(&mut request);
        request
    };

    let owner = Actor::Owner(MemberId(new_id()));
    let rows: Vec<(&str, Actor, ToolRequest, &str)> = vec![
        ("owner", owner, good.clone(), "caller_not_allowed"),
        (
            "another project",
            actor(),
            with(&|r| r.grant_id = foreign_grant.id),
            "cross_project",
        ),
        (
            "another attempt",
            actor(),
            with(&|r| r.grant_id = qa_grant.id),
            "cross_attempt",
        ),
        (
            "unknown grant",
            actor(),
            with(&|r| r.grant_id = Uuid::from_u128(1)),
            "grant_missing",
        ),
        (
            "production",
            actor(),
            with(&|r| r.environment = "production".to_owned()),
            "environment_not_permitted",
        ),
        (
            "other repository",
            actor(),
            with(&|r| r.repository = OTHER_REPO.to_owned()),
            "repository_not_granted",
        ),
        (
            "other version",
            actor(),
            with(&|r| r.version = "b".repeat(40)),
            "version_mismatch",
        ),
        (
            "QA worktree",
            actor(),
            with(&|r| r.worktree = Some(format!("{}-qa", world.qa.run_id))),
            "worktree_mismatch",
        ),
        (
            "QA role",
            actor(),
            with(&|r| r.role = OperationRole::Qa),
            "role_not_granted",
        ),
        (
            "CI by a developer",
            actor(),
            with(&|r| {
                r.operation = Operation::CiStart {
                    workflow: "ci.yml".to_owned(),
                    head_sha: head.clone(),
                }
            }),
            "operation_not_permitted",
        ),
        (
            "main",
            actor(),
            with(&|r| r.branch = "main".to_owned()),
            "branch_not_permitted",
        ),
    ];
    for (count, (what, who, request, label)) in rows.into_iter().enumerate() {
        let submission = ledger
            .submit(&who, &world.developer, &request)
            .await
            .expect("submit");
        let Submission::Denied(denied) = submission else {
            panic!("{what}: {submission:?}");
        };
        assert_eq!(denied.label(), label, "{what}");
        assert_eq!(calls_stored(&world).await, 0, "{what}");
        let audits = world.audits(DENIED_EVENT).await;
        assert_eq!(audits.len(), count + 1, "{what}: one audit row");
        assert_eq!(audits[count]["reason"], label, "{what}");
    }
    assert!(world.github.calls().is_empty());
    assert!(world.github.token_requests().is_empty());

    let accepted = ledger
        .submit(&actor(), &world.developer, &good)
        .await
        .expect("submit");
    assert!(matches!(accepted, Submission::Accepted(_)), "{accepted:?}");
    assert_eq!(calls_stored(&world).await, 1);
}

#[derive(Debug, Clone, Copy)]
enum Ending {
    Expired,
    Revoked,
    LeaseOver,
}

async fn end(world: &World, ending: Ending, grant: Uuid) {
    match ending {
        Ending::Expired => world.advance(61),
        Ending::LeaseOver => world.advance(601),
        Ending::Revoked => {
            let revoked = world
                .ledger()
                .revoke_grant(&actor(), world.project(), grant)
                .await
                .expect("revoke");
            assert!(revoked);
        }
    }
}

fn assert_denial_audit(world: &World, payload: &Value) {
    let keys: Vec<&str> = payload
        .as_object()
        .expect("an object")
        .keys()
        .map(String::as_str)
        .collect();
    let mut keys = keys;
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "attempt_id",
            "operation",
            "reason",
            "role",
            "run_id",
            "schema_version"
        ]
    );
    assert_eq!(payload["schema_version"], 1);
    assert_eq!(payload["operation"], "pr_open");
    assert_eq!(payload["role"], "developer");
    assert_eq!(payload["run_id"], json!(world.developer.run_id));
    assert_eq!(payload["attempt_id"], json!(world.developer.attempt_id));
}

#[tokio::test]
async fn ended_grants_are_denied_and_audited() {
    let endings = [
        (Ending::Expired, "grant_expired"),
        (Ending::Revoked, "grant_revoked"),
        (Ending::LeaseOver, "lease_lost"),
    ];
    for (ending, reason) in endings {
        for after_acceptance in [false, true] {
            let what = format!("{reason}, after acceptance: {after_acceptance}");
            let world = World::new().await;
            let head = world
                .work(OperationRole::Developer, &[("src/a.rs", "// a\n")])
                .await;
            // The expiry case ends a grant of one minute long before the lease.
            let ttl = match ending {
                Ending::Expired => TimeDelta::seconds(60),
                _ => TimeDelta::hours(1),
            };
            let grant = world.grant_for(OperationRole::Developer, ttl).await;
            world.push(&grant, "r-push", &head).await;
            let mark = world.mark();
            let request = world.request(&grant, SENTINEL, pr_open(SENTINEL, SENTINEL));

            if after_acceptance {
                let id = world.accept(OperationRole::Developer, request).await;
                end(&world, ending, grant.id).await;
                let ended = world.execute().await;
                let CallEnd::Denied { denied, .. } = &ended else {
                    panic!("{what}: {ended:?}");
                };
                assert_eq!(end_id(&ended), id, "{what}");
                assert_eq!(denied.label(), reason, "{what}");
                let row = world.call(id).await;
                assert_eq!(row.state, "denied", "{what}");
                assert_eq!(row.denial_reason.as_deref(), Some(reason), "{what}");
            } else {
                end(&world, ending, grant.id).await;
                let submission = world.submit(OperationRole::Developer, request).await;
                let Submission::Denied(denied) = submission else {
                    panic!("{what}: {submission:?}");
                };
                assert_eq!(denied.label(), reason, "{what}");
                assert_eq!(calls_stored(&world).await, 1, "{what}: only the push");
            }
            world.assert_no_calls_since(mark, &what);
            let audits = world.audits(DENIED_EVENT).await;
            assert_eq!(audits.len(), 1, "{what}");
            assert_denial_audit(&world, &audits[0]);
            assert_eq!(audits[0]["reason"], reason, "{what}");
            let leaked: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM olympus.audit_event e WHERE to_jsonb(e)::text LIKE $1",
            )
            .bind(format!("%{SENTINEL}%"))
            .fetch_one(&world.db.admin)
            .await
            .expect("search the audit events");
            assert_eq!(leaked, 0, "{what}");
        }
    }
}

async fn issue(
    world: &World,
    claim: &Claim,
    role: OperationRole,
    repository: &str,
    ttl: TimeDelta,
) -> Result<olympus_domain::tools::ToolGrant, GrantError> {
    world
        .ledger()
        .issue_grant(&actor(), claim, role, repository, ttl)
        .await
}

#[tokio::test]
async fn grant_rules() {
    let world = World::new().await;
    let claim = &world.developer;
    let developer = OperationRole::Developer;
    let hour = TimeDelta::hours(1);
    for repository in ["widgets", "acme/a b"] {
        let refused = issue(&world, claim, developer, repository, hour).await;
        assert!(
            matches!(refused, Err(GrantError::InvalidRepository)),
            "{repository}: {refused:?}"
        );
    }
    for seconds in [59, 4 * 3600 + 1] {
        let refused = issue(&world, claim, developer, REPO, TimeDelta::seconds(seconds)).await;
        assert!(
            matches!(refused, Err(GrantError::TtlOutOfRange)),
            "{seconds}: {refused:?}"
        );
    }

    let third = insert_ready_steps(&world.db, 1, start()).await;
    let third = claim_step(&world.db, &world.clock, third[0]).await;
    let refused = issue(&world, &third, developer, REPO, hour).await;
    assert!(
        matches!(refused, Err(GrantError::NoProtectedPaths)),
        "{refused:?}"
    );
    assert_eq!(
        world.count("SELECT count(*) FROM olympus.tool_grant").await,
        0
    );

    let first = issue(&world, claim, developer, REPO, TimeDelta::seconds(60))
        .await
        .expect("a grant of one minute");
    assert_eq!(first.project_id, claim.project_id);
    assert_eq!(first.attempt_id, claim.attempt_id);
    assert_eq!(first.role, developer);
    assert_eq!(first.repository, REPO);
    assert_eq!(first.environments, ["ci"]);
    assert_eq!(first.operations, role_operations(developer));
    assert_eq!(first.version, world.main);
    assert_eq!(first.expires_at, start() + TimeDelta::seconds(60));
    assert_eq!(first.revoked_at, None);
    let again = issue(&world, claim, developer, REPO, hour)
        .await
        .expect("the same grant");
    assert_eq!(again, first, "the stored grant is returned unchanged");
    for (role, repository) in [(OperationRole::Qa, REPO), (developer, OTHER_REPO)] {
        let refused = issue(&world, claim, role, repository, hour).await;
        assert!(matches!(refused, Err(GrantError::Conflict)), "{refused:?}");
    }
    assert_eq!(
        world.count("SELECT count(*) FROM olympus.tool_grant").await,
        1
    );
    issue(
        &world,
        &world.qa,
        OperationRole::Qa,
        REPO,
        TimeDelta::hours(4),
    )
    .await
    .expect("a grant of four hours");

    let issued = world.audits("tool.grant.issued").await;
    assert_eq!(issued.len(), 2, "one per new grant");
    assert_eq!(
        issued[0],
        json!({"schema_version": 1, "grant_id": first.id, "attempt_id": claim.attempt_id,
               "role": "developer", "repository": REPO})
    );
    let ledger = world.ledger();
    let revoked = ledger
        .revoke_grant(&actor(), claim.project_id, first.id)
        .await;
    assert!(revoked.expect("revoke"));
    let revoked = ledger
        .revoke_grant(&actor(), claim.project_id, first.id)
        .await;
    assert!(!revoked.expect("revoke"), "it is no longer active");
    assert_eq!(
        world.audits("tool.grant.revoked").await,
        [json!({"schema_version": 1, "grant_id": first.id})]
    );

    world.advance(601);
    let refused = issue(
        &world,
        &world.integration,
        OperationRole::Integration,
        REPO,
        hour,
    )
    .await;
    assert!(matches!(refused, Err(GrantError::LeaseLost)), "{refused:?}");
}

#[tokio::test]
async fn replay_is_idempotent() {
    let world = World::new().await;
    let head = world
        .work(OperationRole::Developer, &[("src/a.rs", "// a\n")])
        .await;
    let grant = world.grant(OperationRole::Developer).await;
    let request = world.request(&grant, "r-1", push(&head));
    let id = world
        .accept(OperationRole::Developer, request.clone())
        .await;
    assert_eq!(
        world
            .submit(OperationRole::Developer, request.clone())
            .await,
        Submission::Existing {
            id,
            state: "accepted".to_owned()
        }
    );
    assert!(matches!(world.execute().await, CallEnd::Succeeded { .. }));
    assert_eq!(
        world.submit(OperationRole::Developer, request).await,
        Submission::Existing {
            id,
            state: "succeeded".to_owned()
        }
    );
    let changed = world.request(&grant, "r-1", push(&"c".repeat(40)));
    assert_eq!(
        world.submit(OperationRole::Developer, changed).await,
        Submission::Denied(ToolDenied::RequestIdConflict)
    );
    assert!(
        world
            .executor()
            .execute_next()
            .await
            .expect("execute")
            .is_none()
    );
    let pushes = world
        .github
        .calls()
        .iter()
        .filter(|call| call.endpoint == Endpoint::Push)
        .count();
    assert_eq!(pushes, 1);
    assert_eq!(calls_stored(&world).await, 1);
}

#[tokio::test]
async fn target_state_is_checked() {
    let world = World::new().await;
    let developer = OperationRole::Developer;
    let head = world.work(developer, &[("src/a.rs", "// a\n")]).await;
    let grant = world.grant(developer).await;
    let integration = world.grant(OperationRole::Integration).await;

    let denied = |label: &'static str| {
        move |submission: Submission| {
            let Submission::Denied(denied) = submission else {
                panic!("{label}: {submission:?}");
            };
            assert_eq!(denied.label(), label);
        }
    };
    let request = world.request(&grant, "r-early", pr_open("t", "b"));
    denied("nothing_pushed")(world.submit(developer, request).await);
    assert!(world.github.calls().is_empty());

    world.push(&grant, "r-push", &head).await;
    world.open(&grant, "r-open").await;
    let mark = world.mark();
    let request = world.request(&grant, "r-second", pr_open("t", "b"));
    denied("pull_request_exists")(world.submit(developer, request).await);
    let update = Operation::PrUpdate {
        number: 99,
        title: Some("t".to_owned()),
        body: None,
    };
    let request = world.request(&grant, "r-update", update);
    denied("pull_request_unknown")(world.submit(developer, request).await);
    let ci = Operation::CiStart {
        workflow: "ci.yml".to_owned(),
        head_sha: head.clone(),
    };
    let request = world.request(&integration, "r-ci", ci);
    denied("head_not_pushed")(world.submit(OperationRole::Integration, request).await);
    world.assert_no_calls_since(mark, "denied for the state of the target");
}

#[tokio::test]
async fn only_recorded_heads_are_pushed() {
    let world = World::new().await;
    let developer = OperationRole::Developer;
    let recorded = world.work(developer, &[("src/a.rs", "// a\n")]).await;
    let unrecorded = world.commit(developer, &[("src/b.rs", "// b\n")]);
    let grant = world.grant(developer).await;
    let integration = world.grant(OperationRole::Integration).await;
    // QA has recorded nothing, so a commit on the developer head alone misses its head.
    let tree = crate::support::git(
        &world.mirror_dir(),
        &["rev-parse", &format!("{recorded}^{{tree}}")],
    );
    let without_qa = crate::support::git(
        &world.mirror_dir(),
        &["commit-tree", &tree, "-p", &recorded, "-m", "no QA"],
    );

    let cases = [
        (developer, &grant, "unrecorded", unrecorded),
        (developer, &grant, "base", world.main.clone()),
        (
            OperationRole::Integration,
            &integration,
            "without-qa",
            without_qa,
        ),
    ];
    for (role, grant, name, head) in cases {
        let request = world.request(grant, name, push(&head));
        let id = world.accept(role, request).await;
        let ended = world.execute().await;
        let CallEnd::Denied { denied, .. } = &ended else {
            panic!("{name}: {ended:?}");
        };
        assert_eq!(*denied, ToolDenied::HeadNotRecorded, "{name}");
        assert_eq!(world.call(id).await.state, "denied", "{name}");
    }
    assert!(world.github.calls().is_empty());
    assert!(world.github.token_requests().is_empty());

    // With a QA head that the commit lacks, it is still refused.
    let qa = world
        .work(OperationRole::Qa, &[("tests/acceptance/a.rs", "// qa\n")])
        .await;
    let request = world.request(
        &integration,
        "without-recorded-qa",
        push(&without_qa_of(&world, &recorded)),
    );
    world.accept(OperationRole::Integration, request).await;
    assert!(matches!(world.execute().await, CallEnd::Denied { .. }));
    assert!(world.github.calls().is_empty());
    // With both heads it is pushed.
    let composed = world.compose(&recorded, &qa);
    world.push(&integration, "composed", &composed).await;
    assert_eq!(
        world
            .github
            .branch_tip(REPO, &world.branch(OperationRole::Integration)),
        Some(composed)
    );
}

fn without_qa_of(world: &World, developer: &str) -> String {
    let dir = world.mirror_dir();
    let tree = crate::support::git(&dir, &["rev-parse", &format!("{developer}^{{tree}}")]);
    crate::support::git(
        &dir,
        &["commit-tree", &tree, "-p", developer, "-m", "still no QA"],
    )
}

#[tokio::test]
async fn push_outside_olympus_is_refused() {
    let world = World::new().await;
    let developer = OperationRole::Developer;
    let head = world.work(developer, &[("src/a.rs", "// a\n")]).await;
    let grant = world.grant(developer).await;
    let mut request = world.request(&grant, "r-main", push(&head));
    request.branch = "main".to_owned();
    assert_eq!(
        world.submit(developer, request).await,
        Submission::Denied(ToolDenied::BranchNotPermitted)
    );
    assert!(world.github.calls().is_empty());
    assert!(world.github.token_requests().is_empty());
    assert_eq!(
        world.github.branch_tip(REPO, "main"),
        Some(world.main.clone())
    );
}

#[tokio::test]
async fn project_patterns() {
    let world = World::new().await;
    let ledger = world.ledger();
    let project = world.project();
    let added = ledger.protect_path(&actor(), project, "/scripts/**").await;
    assert!(added.expect("add"));
    let added = ledger.protect_path(&actor(), project, "/scripts/**").await;
    assert!(!added.expect("add again"));
    for invalid in ["**", "/", "/a/../b", "src/x", ""] {
        let refused = ledger.protect_path(&actor(), project, invalid).await;
        assert!(
            matches!(refused, Err(ProtectError::InvalidPattern(_))),
            "{invalid:?}: {refused:?}"
        );
    }
    assert_eq!(
        ledger.protected_patterns(project).await.expect("read"),
        ["/scripts/**", PATTERNS[1], PATTERNS[0]]
    );
    // Two patterns of each of the two projects and one more.
    let audits = world.audits("tool.protected_path.added").await;
    assert_eq!(audits.len(), 5);
    assert_eq!(
        audits[4],
        json!({"schema_version": 1, "pattern": "/scripts/**"})
    );
    for sql in [
        "DELETE FROM olympus.project_protected_path",
        "UPDATE olympus.project_protected_path SET pattern = '/x/**'",
    ] {
        assert!(
            sqlx::query(sql).execute(&world.db.app).await.is_err(),
            "{sql}"
        );
    }
}

#[tokio::test]
async fn pull_request_of_another_repository_is_unknown() {
    let world = World::new().await;
    let developer = OperationRole::Developer;
    let head = world.work(developer, &[("src/a.rs", "// a\n")]).await;
    let grant = world.grant(developer).await;
    world.push(&grant, "r-push", &head).await;
    world.open(&grant, "r-open").await;
    sqlx::query("UPDATE olympus.pull_request SET repository = $1")
        .bind(OTHER_REPO)
        .execute(&world.db.admin)
        .await
        .expect("move the row to another repository");
    let stored = calls_stored(&world).await;
    let mark = world.mark();

    let update = Operation::PrUpdate {
        number: 7,
        title: Some("t".to_owned()),
        body: None,
    };
    let request = world.request(&grant, "r-update", update);
    assert_eq!(
        world.submit(developer, request).await,
        Submission::Denied(ToolDenied::PullRequestUnknown)
    );
    // The run and role still have a pull request.
    let request = world.request(&grant, "r-second", pr_open("t", "b"));
    assert_eq!(
        world.submit(developer, request).await,
        Submission::Denied(ToolDenied::PullRequestExists)
    );
    assert_eq!(calls_stored(&world).await, stored);
    world.assert_no_calls_since(mark, "a row of another repository");
    assert!(
        world
            .executor()
            .execute_next()
            .await
            .expect("execute")
            .is_none()
    );
}

#[tokio::test]
async fn text_with_a_nul_is_denied_and_audited() {
    let world = World::new().await;
    let developer = OperationRole::Developer;
    let grant = world.grant(developer).await;
    let update = |title: Option<&str>, body: Option<&str>| Operation::PrUpdate {
        number: 7,
        title: title.map(str::to_owned),
        body: body.map(str::to_owned),
    };
    let cases = [
        ("open-title", pr_open("a\0b", "b"), "title"),
        ("open-body", pr_open("t", "a\0b"), "body"),
        ("update-title", update(Some("\0"), None), "title"),
        ("update-body", update(None, Some("b\0")), "body"),
    ];
    for (count, (name, operation, field)) in cases.into_iter().enumerate() {
        let request = world.request(&grant, name, operation);
        assert_eq!(
            world.submit(developer, request).await,
            Submission::Denied(ToolDenied::InvalidRequest(field)),
            "{name}"
        );
        let audits = world.audits(DENIED_EVENT).await;
        assert_eq!(audits.len(), count + 1, "{name}: one audit row");
        assert_eq!(audits[count]["reason"], "invalid_request", "{name}");
    }
    assert_eq!(calls_stored(&world).await, 0);
    assert!(world.github.calls().is_empty());
    assert!(world.github.token_requests().is_empty());
}
