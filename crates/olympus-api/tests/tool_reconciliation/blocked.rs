//! What becomes a blocking finding, what releases a key and what authority a resend needs.

use chrono::TimeDelta;
use olympus_app::tools::{
    CallEnd, DispatchGate, OperationLedger, PullRequestReconciler, RECONCILE_EVERY, RecoverReport,
    ToolLedger, WriteResult,
};
use olympus_domain::tools::{BlockReason, OperationRole, Permissions, write_target};
use olympus_postgres::tools::PgPullRequests;
use olympus_testkit::github::Endpoint;
use serde_json::{Value, json};
use std::sync::{Arc, atomic::Ordering};
use uuid::Uuid;

use crate::{
    support::{
        Case, Hooks, KINDS, Kind, Point, assert_finding, case, case_with_ttl, crashed_call,
        edit_title, findings, has_operation, hooked, move_branch, open_foreign, operation,
        operation_id, operations, pr_open, push_to, pushed_case, recover, report, restart,
        snapshot,
    },
    world::{OTHER_REPO, REPO, World, actor, git},
};

fn failed(id: Uuid, reason: &'static str) -> CallEnd {
    CallEnd::Failed { id, reason }
}

async fn assert_failed_call(world: &World, id: Uuid, reason: &str) {
    let call = world.call(id).await;
    assert_eq!(call.state, "failed");
    assert_eq!(call.result, Some(json!({"failure": reason})));
}

/// The operation and its call are blocked with `reason`.
async fn assert_blocked(world: &World, case: &Case, id: Uuid, reason: &str) {
    let row = operation(world, &case.key(world)).await;
    assert_eq!(row.state, "failed", "{reason}");
    assert_eq!(row.blocked_reason.as_deref(), Some(reason));
    assert_failed_call(world, id, reason).await;
    assert_finding(world, case, reason).await;
}

fn writes(world: &World, endpoint: Endpoint, since: usize) -> usize {
    world.github.calls()[since..]
        .iter()
        .filter(|call| call.endpoint == endpoint)
        .count()
}

async fn admin(world: &World, sql: &str) {
    sqlx::query(sql)
        .execute(&world.db.admin)
        .await
        .expect("admin statement");
}

#[tokio::test]
async fn changed_payload_same_key() {
    let world = World::new().await;
    let first_case = case(&world, Kind::PrOpen).await;
    let first = first_case.run_lost(&world, "r-1").await;
    let other = Case {
        operation: pr_open("Another title"),
        grant: first_case.grant.clone(),
        kind: Kind::PrOpen,
        head: first_case.head.clone(),
    };
    let mark = world.mark();
    let (second, end) = other.run(&world, "r-2").await;
    assert_eq!(end, failed(second, "payload_changed"));
    world.assert_no_calls_since(mark, "a changed payload");
    assert_failed_call(&world, second, "payload_changed").await;
    assert_finding(&world, &first_case, "payload_changed").await;
    let row = operation(&world, &first_case.key(&world)).await;
    assert_eq!((row.state.as_str(), row.count), ("uncertain", 1));
    assert_eq!(row.blocked_reason, None);
    assert_eq!(world.call(first).await.state, "performing");

    world.advance(61);
    assert_eq!(recover(&world).await, report(1, 1, 0, 0, 0, 0));
    assert_eq!(
        operation(&world, &first_case.key(&world)).await.state,
        "confirmed"
    );
    assert_eq!(world.call(first).await.state, "succeeded");
}

#[tokio::test]
async fn foreign_edit_is_payload_changed() {
    let world = World::new().await;
    let case = case(&world, Kind::PrOpen).await;
    let id = case.run_lost(&world, "r-1").await;
    edit_title(&world, 7, "Edited by someone").await;
    let since = world.github.calls().len();
    world.advance(60);
    assert_eq!(recover(&world).await, report(1, 0, 0, 1, 0, 0));
    assert_blocked(&world, &case, id, "payload_changed").await;
    assert_eq!(writes(&world, Endpoint::PrCreate, since), 0);
}

#[tokio::test]
async fn wrong_target_blocks() {
    // A pull request that no send of this key made.
    let world = World::new().await;
    let foreign = case(&world, Kind::PrOpen).await;
    let (id, _) = crashed_call(&world, &foreign, Point::ReserveReturn).await;
    let since = world.github.calls().len();
    open_foreign(&world, &world.branch(OperationRole::Developer), "main").await;
    world.advance(301);
    assert_eq!(recover(&world).await, report(1, 0, 0, 1, 0, 0));
    assert_blocked(&world, &foreign, id, "wrong_target").await;
    assert_eq!(
        writes(&world, Endpoint::PrCreate, since),
        1,
        "the foreign one"
    );

    // A pull request with another base.
    let world = World::new().await;
    let based = case(&world, Kind::PrOpen).await;
    let id = based.run_unapplied(&world, "r-1").await;
    let repository = world.github.repo_dir(REPO);
    git(
        &repository,
        &["update-ref", "refs/heads/release", &world.main],
    );
    let since = world.github.calls().len();
    open_foreign(&world, &world.branch(OperationRole::Developer), "release").await;
    world.advance(61);
    assert_eq!(recover(&world).await, report(1, 0, 0, 1, 0, 0));
    assert_blocked(&world, &based, id, "wrong_target").await;
    assert_eq!(
        writes(&world, Endpoint::PrCreate, since),
        1,
        "the foreign one"
    );

    // A stored repository that is not the one of the call.
    let world = World::new().await;
    let stored = case(&world, Kind::PrOpen).await;
    let first = stored.run_lost(&world, "r-1").await;
    sqlx::query("UPDATE olympus.operation SET request = jsonb_set(request, '{repository}', $1)")
        .bind(json!(OTHER_REPO))
        .execute(&world.db.admin)
        .await
        .expect("change the repository");
    let before = operation(&world, &stored.key(&world)).await;
    let mark = world.mark();
    let (second, end) = stored.run(&world, "r-2").await;
    assert_eq!(end, failed(second, "wrong_target"));
    world.assert_no_calls_since(mark, "a wrong target");
    assert_failed_call(&world, second, "wrong_target").await;
    assert_finding(&world, &stored, "wrong_target").await;
    assert_eq!(operation(&world, &stored.key(&world)).await, before);
    assert_eq!(world.call(first).await.state, "performing");
}

/// The recovery of `id` blocks its key without a write, and so does a later call.
async fn assert_diverged(world: &World, case: &Case, id: Uuid) {
    let since = world.github.calls().len();
    world.advance(301);
    assert_eq!(
        recover(world).await,
        report(1, 0, 0, 1, 0, 0),
        "{:?}",
        case.kind
    );
    assert_blocked(world, case, id, "external_state_diverged").await;
    assert_eq!(
        writes(world, case.kind.write(), since),
        0,
        "{:?}",
        case.kind
    );

    world.renew_leases().await;
    let mark = world.mark();
    let (later, end) = case.run(world, "r-later").await;
    assert_eq!(end, failed(later, "external_state_diverged"));
    world.assert_no_calls_since(mark, "a blocked key");
    assert_failed_call(world, later, "external_state_diverged").await;
}

#[tokio::test]
async fn wrong_revision_blocks() {
    // The branch moved after the earlier push.
    let world = World::new().await;
    let (moved, earlier) = pushed_case(&world).await;
    let (id, _) = crashed_call(&world, &moved, Point::ReserveReturn).await;
    let row = operation(&world, &moved.key(&world)).await;
    assert_eq!(row.expected.as_deref(), Some(earlier.as_str()));
    move_branch(&world, &world.branch(OperationRole::Developer), &earlier);
    assert_diverged(&world, &moved, id).await;

    // Someone created the branch of a first push.
    let world = World::new().await;
    let created = case(&world, Kind::Push).await;
    let (id, _) = crashed_call(&world, &created, Point::ReserveReturn).await;
    let row = operation(&world, &created.key(&world)).await;
    assert_eq!(row.expected.as_deref(), Some("absent"));
    move_branch(&world, &world.branch(OperationRole::Developer), &world.main);
    assert_diverged(&world, &created, id).await;

    // Someone edited the pull request before the update.
    let world = World::new().await;
    let edited = case(&world, Kind::PrUpdate).await;
    let (id, _) = crashed_call(&world, &edited, Point::ReserveReturn).await;
    edit_title(&world, 7, "Edited by someone").await;
    assert_diverged(&world, &edited, id).await;
}

#[tokio::test]
async fn unresolved_response_denial() {
    for kind in KINDS {
        let world = World::new().await;
        let case = case(&world, kind).await;
        let since = world.github.calls().len();
        let id = case.run_lost(&world, "r-1").await;

        // At 61 s and at 122 s the read fails.
        for status in [500, 403] {
            world.advance(61);
            world.github.fail_next(kind.read(), status);
            assert_eq!(
                recover(&world).await,
                report(1, 0, 0, 0, 1, 0),
                "{kind:?} {status}"
            );
            let row = operation(&world, &case.key(&world)).await;
            assert_eq!(row.state, "uncertain", "{kind:?}");
            assert_eq!(row.count, 1);
            assert!(row.unverifiable_reported);
            assert_eq!(world.call(id).await.state, "performing");
            assert_finding(&world, &case, "reconcile_unverifiable").await;
            assert_eq!(writes(&world, kind.write(), since), 1, "{kind:?}");
        }

        world.advance(61);
        assert_eq!(recover(&world).await, report(1, 1, 0, 0, 0, 0), "{kind:?}");
        assert_eq!(world.call(id).await.state, "succeeded", "{kind:?}");
        assert_eq!(case.effects(&world, since), (1, 1), "{kind:?}");
    }
}

#[tokio::test]
async fn first_read_failure_reserves_nothing() {
    let world = World::new().await;
    let case = case(&world, Kind::Push).await;
    let since = world.github.calls().len();
    world.github.fail_next(Endpoint::BranchHead, 500);
    let (id, end) = case.run(&world, "r-1").await;
    assert_eq!(end, failed(id, "server"));
    assert!(!has_operation(&world, &case.key(&world)).await);
    assert_eq!(operation_id(&world, id).await, None);
    assert_failed_call(&world, id, "server").await;
    assert_eq!(case.effects(&world, since), (0, 0));
}

#[tokio::test]
async fn refused_write_releases_the_key() {
    let world = World::new().await;
    let case = case(&world, Kind::PrOpen).await;
    world.github.fail_next(Endpoint::PrCreate, 422);
    let (first, end) = case.run(&world, "r-1").await;
    assert_eq!(end, failed(first, "validation"));
    let released = operation(&world, &case.key(&world)).await;
    assert_eq!((released.state.as_str(), released.count), ("failed", 1));
    assert_eq!(released.blocked_reason, None);
    assert_eq!(released.result, Some(json!({"failure": "validation"})));
    assert_failed_call(&world, first, "validation").await;

    let (second, end) = case.run(&world, "r-2").await;
    assert!(matches!(end, CallEnd::Succeeded { .. }), "{end:?}");
    let row = operation(&world, &case.key(&world)).await;
    assert_eq!(row.id, released.id, "the row is reused");
    assert_eq!((row.state.as_str(), row.count), ("confirmed", 1));
    assert_eq!(operation_id(&world, second).await, Some(row.id));
    assert_eq!(world.github.pull_requests(REPO).len(), 1);
}

#[derive(Debug, Clone, Copy)]
enum Loss {
    Revoked,
    Expired,
    Lease,
}

#[tokio::test]
async fn recovery_checks_authority() {
    let losses = [
        (Loss::Revoked, "grant_revoked", 301),
        (Loss::Expired, "grant_expired", 301),
        (Loss::Lease, "lease_lost", 601),
    ];
    for (loss, reason, after) in losses {
        let world = World::new().await;
        let ttl = match loss {
            Loss::Expired => TimeDelta::seconds(120),
            Loss::Revoked | Loss::Lease => TimeDelta::hours(1),
        };
        let case = case_with_ttl(&world, Kind::Push, ttl).await;
        let (id, _) = crashed_call(&world, &case, Point::ReserveReturn).await;
        if matches!(loss, Loss::Revoked) {
            world
                .ledger()
                .revoke_grant(&actor(), world.project(), case.grant.id)
                .await
                .expect("revoke");
        }
        let since = world.github.calls().len();
        world.advance(after);
        assert_eq!(recover(&world).await, report(1, 0, 0, 0, 0, 1), "{reason}");
        let call = world.call(id).await;
        assert_eq!(call.state, "denied", "{reason}");
        assert_eq!(call.denial_reason.as_deref(), Some(reason));
        let row = operation(&world, &case.key(&world)).await;
        assert_eq!((row.state.as_str(), row.count), ("failed", 0), "{reason}");
        assert_eq!(row.blocked_reason, None, "{reason}: released");
        assert_eq!(writes(&world, Endpoint::Push, since), 0, "{reason}");
        assert_eq!(world.audits("tool.operation.denied").await.len(), 1);
    }
}

#[tokio::test]
async fn applied_write_is_confirmed_without_authority() {
    let world = World::new().await;
    let case = case(&world, Kind::Push).await;
    let since = world.github.calls().len();
    let id = case.run_lost(&world, "r-1").await;
    world.advance(601);
    assert_eq!(recover(&world).await, report(1, 1, 0, 0, 0, 0));
    assert_eq!(world.call(id).await.state, "succeeded");
    assert_eq!(case.effects(&world, since), (1, 1));
}

#[tokio::test]
async fn denial_after_unknown_send_blocks() {
    for kind in [Kind::PrOpen, Kind::Ci] {
        let world = World::new().await;
        let case = case(&world, kind).await;
        let since = world.github.calls().len();
        let id = case.run_unapplied(&world, "r-1").await;
        world
            .ledger()
            .revoke_grant(&actor(), world.project(), case.grant.id)
            .await
            .expect("revoke");
        world.advance(61);
        assert_eq!(recover(&world).await, report(1, 0, 0, 1, 0, 0), "{kind:?}");
        let row = operation(&world, &case.key(&world)).await;
        assert_eq!(row.state, "failed");
        assert_eq!(
            row.blocked_reason.as_deref(),
            Some("reconcile_unverifiable")
        );
        assert_finding(&world, &case, "reconcile_unverifiable").await;
        let call = world.call(id).await;
        assert_eq!(call.state, "denied");
        assert_eq!(call.denial_reason.as_deref(), Some("grant_revoked"));

        admin(&world, "UPDATE olympus.tool_grant SET revoked_at = NULL").await;
        let mark = world.mark();
        let (later, end) = case.run(&world, "r-2").await;
        assert_eq!(end, failed(later, "reconcile_unverifiable"), "{kind:?}");
        world.assert_no_calls_since(mark, "a blocked key");
        assert_eq!(case.effects(&world, since), (0, 0), "{kind:?}");
    }
}

/// A `pr_open` whose first send was not applied and a second call of its key, one second
/// later, so that the first call is the oldest.
async fn two_calls_one_open(world: &World) -> (Case, Uuid, Uuid) {
    let case = case(world, Kind::PrOpen).await;
    let first = case.run_unapplied(world, "r-1").await;
    world.advance(1);
    let (second, end) = case.run(world, "r-2").await;
    assert!(
        matches!(
            end,
            CallEnd::Unknown {
                reason: "in_progress",
                ..
            }
        ),
        "{end:?}"
    );
    (case, first, second)
}

async fn outdate(world: &World, id: Uuid) {
    sqlx::query("UPDATE olympus.tool_call SET fencing_token = fencing_token + 1 WHERE id = $1")
        .bind(id)
        .execute(&world.db.admin)
        .await
        .expect("outdate the fencing token");
}

#[tokio::test]
async fn one_denial_leaves_the_other_call() {
    let world = World::new().await;
    let (lone, first, second) = two_calls_one_open(&world).await;
    let since = world.github.calls().len();
    outdate(&world, first).await;
    world.advance(60);
    assert_eq!(recover(&world).await, report(1, 0, 0, 0, 0, 1));
    let row = operation(&world, &lone.key(&world)).await;
    assert_eq!((row.state.as_str(), row.count), ("uncertain", 1));
    let call = world.call(first).await;
    assert_eq!(call.state, "denied");
    assert_eq!(call.denial_reason.as_deref(), Some("lease_lost"));
    assert_eq!(world.call(second).await.state, "performing");

    world.advance(61);
    assert_eq!(recover(&world).await, report(1, 1, 1, 0, 0, 0));
    assert_eq!(lone.effects(&world, since), (1, 1));
    assert_eq!(world.call(first).await.state, "denied");
    assert_eq!(world.call(second).await.state, "succeeded");

    let world = World::new().await;
    let (both, first, second) = two_calls_one_open(&world).await;
    let since = world.github.calls().len();
    outdate(&world, first).await;
    outdate(&world, second).await;
    world.advance(60);
    assert_eq!(recover(&world).await, report(1, 0, 0, 0, 0, 1));
    world.advance(61);
    assert_eq!(recover(&world).await, report(1, 0, 0, 1, 0, 0));
    let row = operation(&world, &both.key(&world)).await;
    assert_eq!(row.state, "failed");
    assert_eq!(
        row.blocked_reason.as_deref(),
        Some("reconcile_unverifiable")
    );
    assert_finding(&world, &both, "reconcile_unverifiable").await;
    for id in [first, second] {
        assert_eq!(world.call(id).await.state, "denied");
    }
    assert_eq!(both.effects(&world, since), (0, 0));
}

/// Every method of the ledger with captured values changes nothing.
async fn assert_stale(
    world: &World,
    hooks: &Hooks,
    record: &olympus_app::tools::OperationRecord,
    complete: bool,
    what: &str,
) {
    let ledger = world.ledger();
    let call = hooks.call();
    let before = snapshot(world).await;
    ledger
        .mark_uncertain(&call, record)
        .await
        .expect("mark_uncertain");
    ledger
        .mark_unreadable(&actor(), &call, record)
        .await
        .expect("mark_unreadable");
    let blocked = ledger
        .block(&actor(), &call, record, BlockReason::ExternalStateDiverged)
        .await
        .expect("block");
    assert!(!blocked, "{what}");
    let refused = ledger
        .refused(&actor(), &call, record, "validation")
        .await
        .expect("refused");
    assert!(!refused, "{what}");
    if complete {
        let result = WriteResult::CiStarted {
            operation_key: "stale".to_owned(),
            workflow_run_id: Some(1),
        };
        ledger
            .complete(&actor(), &call, &result, &[])
            .await
            .expect("complete");
    }
    let gate = ledger
        .mark_dispatched(&actor(), &call, record)
        .await
        .expect("mark_dispatched");
    assert!(matches!(gate, DispatchGate::Taken), "{what}: {gate:?}");
    assert_eq!(snapshot(world).await, before, "{what}");
}

#[tokio::test]
async fn stale_ledger_calls_change_nothing() {
    // A confirmed operation.
    let world = World::new().await;
    let confirmed = case(&world, Kind::Push).await;
    confirmed.accept(&world, "r-1").await;
    let hooks = Hooks::new();
    let end = hooked(&world, &hooks)
        .execute_next()
        .await
        .expect("execute");
    assert!(matches!(end, Some(CallEnd::Succeeded { .. })), "{end:?}");
    assert_stale(&world, &hooks, &hooks.record(), true, "confirmed").await;

    // A row that was released and reopened by a second call.
    let world = World::new().await;
    let released = case(&world, Kind::PrOpen).await;
    released.accept(&world, "r-1").await;
    world.github.fail_next(Endpoint::PrCreate, 422);
    let first = Hooks::new();
    let end = hooked(&world, &first)
        .execute_next()
        .await
        .expect("execute");
    assert!(matches!(end, Some(CallEnd::Failed { .. })), "{end:?}");
    let (reopened, _) = crashed_call(&world, &released, Point::ReserveReturn).await;
    let row = operation(&world, &released.key(&world)).await;
    assert_eq!((row.state.as_str(), row.count), ("reserved", 0));
    assert_eq!(world.call(reopened).await.state, "performing");
    assert_stale(&world, &first, &first.record(), true, "reopened").await;

    // The record of send 1 after send 2.
    let world = World::new().await;
    let twice = case(&world, Kind::PrOpen).await;
    world.github.fail_next(Endpoint::PrCreate, 500);
    world.github.fail_next(Endpoint::PrCreate, 500);
    let id = twice.accept(&world, "r-1").await;
    let hooks = Hooks::new();
    hooked(&world, &hooks)
        .execute_next()
        .await
        .expect("execute");
    let record = hooks.record();
    assert_eq!(record.dispatch_count, 1);
    world.advance(61);
    assert_eq!(recover(&world).await, report(1, 0, 1, 0, 1, 0));
    assert_eq!(operation(&world, &twice.key(&world)).await.count, 2);
    assert_eq!(world.call(id).await.state, "performing");
    assert_stale(&world, &hooks, &record, false, "count 2").await;
}

#[tokio::test]
async fn recovery_keeps_an_existing_pull_request_row() {
    let world = World::new().await;
    let case = case(&world, Kind::PrOpen).await;
    let id = case.run_lost(&world, "r-1").await;
    sqlx::query(
        "INSERT INTO olympus.pull_request (id,project_id,run_id,role,repository,number,url,\
         head_ref,base_ref,head_sha,state,check_state,review_state,flagged_paths,\
         flagged_head_sha,provider_updated_at,created_at,updated_at) VALUES \
         ($1,$2,$3,'developer',$4,7,'https://example.invalid/7',$5,'main',$6,'open','none',\
         'none','{}',$6,$7,$7,$7)",
    )
    .bind(Uuid::now_v7())
    .bind(world.project().as_uuid())
    .bind(world.developer.run_id.as_uuid())
    .bind(REPO)
    .bind(world.branch(OperationRole::Developer))
    .bind(&case.head)
    .bind(world.now())
    .execute(&world.db.admin)
    .await
    .expect("insert a pull request row");

    world.advance(61);
    assert_eq!(recover(&world).await, report(1, 1, 0, 0, 0, 0));
    assert_eq!(
        operation(&world, &case.key(&world)).await.state,
        "confirmed"
    );
    assert_eq!(world.call(id).await.state, "succeeded");
    assert_eq!(world.pull_rows().await.len(), 1);
    assert!(
        world
            .history("delivery.pull_request.opened")
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn reopened_row_holds_the_new_request() {
    let world = World::new().await;
    let first = case(&world, Kind::PrOpen).await;
    world.github.fail_next(Endpoint::PrCreate, 422);
    let (_, end) = first.run(&world, "r-1").await;
    assert!(matches!(end, CallEnd::Failed { .. }), "{end:?}");
    let released = operation(&world, &first.key(&world)).await;

    world.advance(1);
    let second = Case {
        operation: pr_open("A new title"),
        grant: first.grant.clone(),
        kind: Kind::PrOpen,
        head: first.head.clone(),
    };
    let id = second.run_lost(&world, "r-2").await;
    let row = operation(&world, &second.key(&world)).await;
    assert_eq!(row.id, released.id);
    assert_eq!(
        row.request,
        json!({"repository": REPO,
               "target": write_target(&second.request(&world, "key"))})
    );
    assert_eq!(row.kind, "tool_pr_open");
    assert_eq!(row.step_id, world.developer.step_id.as_uuid());
    assert_eq!(row.updated_at, world.now());
    assert_eq!(row.blocked_reason, None);

    world.advance(61);
    assert_eq!(recover(&world).await, report(1, 1, 0, 0, 0, 0));
    assert_eq!(world.call(id).await.state, "succeeded");
    assert!(findings(&world, "payload_changed").await.is_empty());
    assert_eq!(world.github.pull_requests(REPO)[0]["title"], "A new title");
}

#[tokio::test]
async fn existing_ci_run_is_confirmed_without_dispatch() {
    let world = World::new().await;
    let case = case(&world, Kind::Ci).await;
    world.github.fail_next(Endpoint::Dispatch, 422);
    let (first, end) = case.run(&world, "r-1").await;
    assert_eq!(end, failed(first, "validation"));

    let token = world
        .client()
        .installation_token(REPO, &Permissions::from([("actions", "write")]))
        .await
        .expect("a token");
    let inputs = std::collections::BTreeMap::from([(
        "olympus_operation_key".to_owned(),
        case.ci_input(&world),
    )]);
    let branch = world.branch(OperationRole::Integration);
    world
        .client()
        .dispatch_workflow(&token, "ci.yml", &branch, &inputs)
        .await
        .expect("dispatch");

    let since = world.github.calls().len();
    let (id, end) = case.run(&world, "r-2").await;
    let result = json!({"operation_key": case.ci_input(&world), "workflow_run_id": 1001});
    assert_eq!(
        end,
        CallEnd::Succeeded {
            id,
            result: result.clone()
        }
    );
    assert_eq!(writes(&world, Endpoint::Dispatch, since), 0);
    assert_eq!(world.github.dispatches().len(), 1);
    assert_eq!(world.call(id).await.result, Some(result));
}

#[tokio::test]
async fn lost_push_reflags_pull_request() {
    let world = World::new().await;
    let developer = OperationRole::Developer;
    let first = world.work(developer, &[("src/a.rs", "// a\n")]).await;
    let grant = world.grant(developer).await;
    world.push(&grant, "pre-push", &first).await;
    world.open(&grant, "pre-open").await;

    let head = world
        .work(
            developer,
            &[("Dockerfile", "FROM scratch\nLABEL changed=1\n")],
        )
        .await;
    let case = Case {
        kind: Kind::Push,
        grant,
        operation: push_to(&head),
        head: head.clone(),
    };
    case.run_lost(&world, "r-1").await;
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
    .pass(10)
    .await
    .expect("a pass");
    let row = world.pull_row(7).await;
    assert_eq!(row.head_sha, head);
    assert!(row.protected_flagged);
    assert_eq!(row.flagged_head_sha, first);

    world.advance(61);
    assert_eq!(recover(&world).await, report(1, 1, 0, 0, 0, 0));
    let row = world.pull_row(7).await;
    assert_eq!(row.flagged_paths, ["Dockerfile"]);
    assert_eq!(row.flagged_head_sha, row.head_sha);
    assert_eq!(row.head_sha, head);
    assert_eq!(findings(&world, "protected_path_change").await.len(), 1);
}

/// `recover` while `changes` of the worktree repository always fails.
async fn recover_failing(world: &World) -> RecoverReport {
    let hooks = Hooks::new();
    hooks.fail_changes.store(true, Ordering::SeqCst);
    hooked(world, &hooks).recover(10).await.expect("recover")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sent {
    /// The process stopped before the reservation.
    Unreserved,
    /// The process stopped after the reservation.
    Reserved,
    /// The first send was not applied and its outcome is unknown.
    Unknown,
}

#[tokio::test]
async fn permanent_prepare_error_ends_the_call() {
    for sent in [Sent::Unreserved, Sent::Reserved, Sent::Unknown] {
        let world = World::new().await;
        let case = case(&world, Kind::Push).await;
        let since = world.github.calls().len();
        let id = match sent {
            Sent::Unreserved => crashed_call(&world, &case, Point::ReserveEntry).await.0,
            Sent::Reserved => crashed_call(&world, &case, Point::ReserveReturn).await.0,
            Sent::Unknown => case.run_unapplied(&world, "r-1").await,
        };
        let attempted = writes(&world, Endpoint::Push, since);

        world.advance(301);
        assert_eq!(
            recover_failing(&world).await,
            RecoverReport {
                errors: 1,
                ..report(1, 0, 0, 0, 0, 0)
            },
            "{sent:?}"
        );
        assert_eq!(world.call(id).await.state, "performing", "{sent:?}");

        world.advance(3300);
        let ended = recover_failing(&world).await;
        assert_eq!(ended.examined, 1, "{sent:?}");
        if sent == Sent::Unknown {
            assert_eq!(ended, report(1, 0, 0, 1, 0, 0));
            assert_blocked(&world, &case, id, "reconcile_unverifiable").await;
        } else {
            assert_eq!(ended, report(1, 0, 0, 0, 0, 1), "{sent:?}");
            assert_failed_call(&world, id, "prepare_failed").await;
            assert!(findings(&world, "reconcile_unverifiable").await.is_empty());
            if sent == Sent::Reserved {
                let row = operation(&world, &case.key(&world)).await;
                assert_eq!((row.state.as_str(), row.blocked_reason), ("failed", None));
            } else {
                assert!(!has_operation(&world, &case.key(&world)).await);
            }
        }
        assert_eq!(
            writes(&world, Endpoint::Push, since),
            attempted,
            "{sent:?}: no write after the error started"
        );
        assert_eq!(case.effects(&world, since), (0, 0), "{sent:?}");
    }
}

#[tokio::test]
async fn operation_row_rules() {
    let world = World::new().await;
    let insert =
        |key: &'static str, kind: &'static str, count: i32, reason: Option<&'static str>| {
            sqlx::query(
                "INSERT INTO olympus.operation (id,project_id,run_id,step_id,operation_key,kind,\
             state,request,dispatch_count,blocked_reason,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,$6,'reserved','{}',$7,$8,$9,$9)",
            )
            .bind(Uuid::now_v7())
            .bind(world.project().as_uuid())
            .bind(world.developer.run_id.as_uuid())
            .bind(world.developer.step_id.as_uuid())
            .bind(key)
            .bind(kind)
            .bind(count)
            .bind(reason)
            .bind(world.now())
            .execute(&world.db.admin)
        };
    insert("valid", "other", 2, Some("wrong_target"))
        .await
        .expect("the limits are allowed");
    for (key, count, reason) in [
        ("three", 3, None),
        ("minus", -1, None),
        ("unknown", 0, Some("something_else")),
    ] {
        let refused = insert(key, "other", count, reason).await;
        let error = refused.expect_err(key);
        assert_eq!(
            error
                .as_database_error()
                .and_then(|error| error.code())
                .as_deref(),
            Some("23514"),
            "{key}: {error}"
        );
    }
    admin(&world, "DELETE FROM olympus.operation").await;
    insert("rust-core", "other", 0, None)
        .await
        .expect("a reserved row of rust-core");
    let before: Vec<Value> = sqlx::query_scalar("SELECT to_jsonb(o) FROM olympus.operation o")
        .fetch_all(&world.db.admin)
        .await
        .expect("read");
    world.advance(10_000);
    assert_eq!(
        restart(&world).recover(10).await.expect("recover"),
        report(0, 0, 0, 0, 0, 0)
    );
    let after: Vec<Value> = sqlx::query_scalar("SELECT to_jsonb(o) FROM olympus.operation o")
        .fetch_all(&world.db.admin)
        .await
        .expect("read");
    assert_eq!(after, before);
    assert!(
        operations(&world)
            .await
            .iter()
            .all(|row| row.kind == "other")
    );
}

#[tokio::test]
async fn permanently_unreadable_operation_is_blocked_without_a_write() {
    let world = World::new().await;
    let case = case(&world, Kind::Push).await;
    let since = world.github.calls().len();
    let id = case.run_unapplied(&world, "r-1").await;
    let attempted = writes(&world, Endpoint::Push, since);

    world.advance(61);
    world.github.fail_next(Endpoint::BranchHead, 500);
    assert_eq!(recover(&world).await, report(1, 0, 0, 0, 1, 0));
    assert_eq!(world.call(id).await.state, "performing");

    world.advance(3600);
    world.github.fail_next(Endpoint::BranchHead, 500);
    assert_eq!(recover(&world).await, report(1, 0, 0, 1, 0, 0));
    assert_blocked(&world, &case, id, "reconcile_unverifiable").await;
    assert_eq!(writes(&world, Endpoint::Push, since), attempted);
    assert_eq!(case.effects(&world, since), (0, 0));
}
