//! Lost answers, unaccepted writes, repeated keys and concurrent callers.

use std::time::Duration;

use olympus_app::tools::CallEnd;
use olympus_domain::tools::OperationRole;
use olympus_testkit::github::Endpoint;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    support::{
        Case, Hooks, KINDS, Kind, Point, assert_finding, case, findings, hooked, operation,
        operation_id, operations, recover, report,
    },
    world::{World, end_id},
};

const KINDS_WITHOUT_PR_OPEN: [Kind; 3] = [Kind::Push, Kind::PrUpdate, Kind::Ci];

fn assert_unknown(end: &CallEnd, id: Uuid, reason: Option<&str>) {
    let CallEnd::Unknown {
        id: ended,
        reason: why,
    } = end
    else {
        panic!("not unknown: {end:?}");
    };
    assert_eq!(*ended, id);
    if let Some(reason) = reason {
        assert_eq!(*why, reason);
    }
}

#[tokio::test]
async fn lost_response_resolves_after_restart() {
    for kind in KINDS {
        let world = World::new().await;
        let case = case(&world, kind).await;
        let since = world.github.calls().len();
        world.github.lose_response(kind.write(), 1);
        let (id, end) = case.run(&world, "r-1").await;
        assert_unknown(&end, id, None);
        let row = operation(&world, &case.key(&world)).await;
        assert_eq!(
            (row.state.as_str(), row.count),
            ("uncertain", 1),
            "{kind:?}"
        );
        assert_eq!(world.call(id).await.state, "performing");

        world.advance(30);
        assert_eq!(recover(&world).await, report(0, 0, 0, 0, 0, 0), "{kind:?}");
        world.advance(31);
        assert_eq!(recover(&world).await, report(1, 1, 0, 0, 0, 0), "{kind:?}");

        assert_eq!(case.effects(&world, since), (1, 1), "{kind:?}");
        let call = world.call(id).await;
        assert_eq!(call.state, "succeeded", "{kind:?}");
        case.assert_result(&world, call.result.as_ref().expect("a result"));
        let row = operation(&world, &case.key(&world)).await;
        assert_eq!(
            (row.state.as_str(), row.count),
            ("confirmed", 1),
            "{kind:?}"
        );
        assert_eq!(row.result, call.result);
    }
}

#[tokio::test]
async fn not_applied_is_sent_once_more() {
    for kind in KINDS {
        let world = World::new().await;
        let case = case(&world, kind).await;
        let since = world.github.calls().len();
        let id = case.run_unapplied(&world, "r-1").await;
        assert_eq!(case.effects(&world, since), (0, 0), "{kind:?}");

        world.advance(61);
        assert_eq!(recover(&world).await, report(1, 1, 1, 0, 0, 0), "{kind:?}");
        assert_eq!(case.effects(&world, since), (1, 1), "{kind:?}");
        let row = operation(&world, &case.key(&world)).await;
        assert_eq!(
            (row.state.as_str(), row.count),
            ("confirmed", 2),
            "{kind:?}"
        );
        assert_eq!(world.call(id).await.state, "succeeded", "{kind:?}");
    }
}

#[tokio::test]
async fn second_unknown_send_blocks() {
    // The kind and the status of the second send.
    for (kind, second) in [(Kind::Ci, 500), (Kind::PrOpen, 500), (Kind::PrOpen, 422)] {
        let what = format!("{kind:?} {second}");
        let world = World::new().await;
        let case = case(&world, kind).await;
        let since = world.github.calls().len();
        world.github.fail_next(kind.write(), 500);
        world.github.fail_next(kind.write(), second);
        let (id, end) = case.run(&world, "r-1").await;
        assert_unknown(&end, id, Some("server"));

        world.advance(61);
        assert_eq!(recover(&world).await, report(1, 0, 1, 0, 1, 0), "{what}");
        assert_eq!(world.call(id).await.state, "performing", "{what}");
        let row = operation(&world, &case.key(&world)).await;
        assert_eq!((row.state.as_str(), row.count), ("uncertain", 2), "{what}");

        world.advance(61);
        assert_eq!(recover(&world).await, report(1, 0, 0, 1, 0, 0), "{what}");
        let row = operation(&world, &case.key(&world)).await;
        assert_eq!(row.state, "failed", "{what}");
        assert_eq!(
            row.blocked_reason.as_deref(),
            Some("reconcile_unverifiable"),
            "{what}"
        );
        let call = world.call(id).await;
        assert_eq!(call.state, "failed", "{what}");
        assert_eq!(
            call.result,
            Some(json!({"failure": "reconcile_unverifiable"}))
        );
        assert_finding(&world, &case, "reconcile_unverifiable").await;
        assert_eq!(case.effects(&world, since), (0, 0), "{what}");
        let sends = world.github.calls()[since..]
            .iter()
            .filter(|call| call.endpoint == kind.write())
            .count();
        assert_eq!(sends, 2, "{what}: no third send");
        world.advance(400);
        assert_eq!(recover(&world).await, report(0, 0, 0, 0, 0, 0), "{what}");
    }
}

#[tokio::test]
async fn same_key_after_success() {
    for kind in KINDS_WITHOUT_PR_OPEN {
        let world = World::new().await;
        let case = case(&world, kind).await;
        let (first_id, first) = case.run(&world, "r-1").await;
        let CallEnd::Succeeded { result: first, .. } = first else {
            panic!("{kind:?}: {first:?}");
        };
        let rows = operations(&world).await.len();
        let mark = world.mark();

        let (id, end) = case.run(&world, "r-2").await;
        assert_eq!(end, CallEnd::Succeeded { id, result: first }, "{kind:?}");
        world.assert_no_calls_since(mark, "a confirmed key");
        assert_eq!(operations(&world).await.len(), rows, "{kind:?}");
        let call = world.call(id).await;
        assert_eq!(call.state, "succeeded", "{kind:?}");
        assert_eq!(call.result, world.call(first_id).await.result, "{kind:?}");
        case.assert_result(&world, &call.result.expect("a result"));
        assert_eq!(
            operation_id(&world, id).await,
            operation_id(&world, first_id).await
        );
    }
}

#[tokio::test]
async fn same_key_while_unresolved() {
    let world = World::new().await;
    let case = case(&world, Kind::PrOpen).await;
    let since = world.github.calls().len();
    let first = case.run_lost(&world, "r-1").await;
    let mark = world.mark();

    let (second, end) = case.run(&world, "r-2").await;
    assert_unknown(&end, second, Some("in_progress"));
    world.assert_no_calls_since(mark, "a held key");
    assert_eq!(world.call(second).await.state, "performing");
    assert_eq!(
        operation_id(&world, second).await,
        operation_id(&world, first).await
    );

    world.advance(61);
    assert_eq!(recover(&world).await, report(1, 1, 0, 0, 0, 0));
    assert_eq!(case.effects(&world, since), (1, 1));
    for id in [first, second] {
        let call = world.call(id).await;
        assert_eq!(call.state, "succeeded");
        case.assert_result(&world, &call.result.expect("a result"));
    }
    assert_eq!(world.history("delivery.pull_request.opened").await.len(), 1);
    assert_eq!(
        world
            .history("tool.operation.succeeded")
            .await
            .iter()
            .filter(|(_, payload)| payload["operation"] == "pr_open")
            .count(),
        2
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_executors_one_key() {
    let world = World::new().await;
    let case = case(&world, Kind::Push).await;
    let since = world.github.calls().len();
    let ids = [
        case.accept(&world, "r-1").await,
        case.accept(&world, "r-2").await,
    ];
    let (first, second) = (world.executor(), world.executor());
    let (a, b) = tokio::join!(first.execute_next(), second.execute_next());
    let ends: Vec<CallEnd> = [a, b]
        .into_iter()
        .map(|end| end.expect("execute").expect("an accepted call"))
        .collect();
    assert!(
        ends.iter()
            .any(|end| matches!(end, CallEnd::Succeeded { .. })),
        "{ends:?}"
    );
    for end in &ends {
        if !matches!(end, CallEnd::Succeeded { .. }) {
            assert_unknown(end, end_id(end), Some("in_progress"));
        }
    }
    assert_eq!(case.effects(&world, since), (1, 1));
    let rows = operations(&world).await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].state, "confirmed");
    for id in ids {
        assert_eq!(world.call(id).await.state, "succeeded");
    }
}

/// Waits until a transaction of the fixture waits for a lock.
async fn until_blocked(world: &World) {
    for _ in 0..1000 {
        let waiting = world
            .count(
                "SELECT count(*) FROM pg_stat_activity \
                 WHERE datname = current_database() AND wait_event_type = 'Lock'",
            )
            .await;
        if waiting > 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("no transaction waits for a lock");
}

/// Confirms the `uncertain` operation of `lost` in an open transaction, runs `waiting`, and
/// commits once it blocks.
async fn finish_while_joining<T>(
    world: &World,
    case: &Case,
    lost: Uuid,
    waiting: impl Future<Output = T>,
) -> (T, Value) {
    let result = json!({
        "branch": world.branch(OperationRole::Developer),
        "sha": case.head,
        "flagged": ["Dockerfile"],
    });
    let mut tx = world.db.admin.begin().await.expect("begin");
    let confirmed = sqlx::query(
        "UPDATE olympus.operation SET state = 'confirmed', result = $1, updated_at = $2 \
         WHERE operation_key = $3 AND state = 'uncertain'",
    )
    .bind(&result)
    .bind(world.now())
    .bind(case.key(world))
    .execute(&mut *tx)
    .await
    .expect("confirm the operation");
    assert_eq!(confirmed.rows_affected(), 1);
    sqlx::query(
        "UPDATE olympus.tool_call SET state = 'succeeded', result = $1, finished_at = $2, \
         updated_at = $2 WHERE id = $3",
    )
    .bind(&result)
    .bind(world.now())
    .bind(lost)
    .execute(&mut *tx)
    .await
    .expect("end the call");
    let (end, ()) = tokio::join!(waiting, async {
        until_blocked(world).await;
        tx.commit().await.expect("commit");
    });
    (end, result)
}

async fn assert_joined(world: &World, id: Uuid, end: &CallEnd, stored: &Value) {
    let mut result = stored.clone();
    result.as_object_mut().expect("an object").remove("flagged");
    assert_eq!(*end, CallEnd::Succeeded { id, result });
    let call = world.call(id).await;
    assert_eq!(call.state, "succeeded");
    assert_eq!(call.result.as_ref(), Some(stored));
    assert_eq!(
        world
            .count("SELECT count(*) FROM olympus.tool_call WHERE state = 'performing'")
            .await,
        0
    );
    let pushes = world
        .github
        .calls()
        .iter()
        .filter(|call| call.endpoint == Endpoint::Push)
        .count();
    assert_eq!(pushes, 1, "only the lost write");
    assert_eq!(operations(world).await.len(), 1);
    assert!(findings(world, "payload_changed").await.is_empty());
}

#[tokio::test]
async fn join_waits_for_a_finishing_operation() {
    // The join of an existing row.
    let world = World::new().await;
    let joining = case(&world, Kind::Push).await;
    let lost = joining.run_lost(&world, "r-lost").await;
    let id = joining.accept(&world, "r-join").await;
    let executor = world.executor();
    let (end, stored) = finish_while_joining(&world, &joining, lost, executor.execute_next()).await;
    let end = end.expect("execute").expect("an accepted call");
    assert_joined(&world, id, &end, &stored).await;

    // The reservation that meets a row made after its join.
    let world = World::new().await;
    let racing = case(&world, Kind::Push).await;
    let paused = racing.accept(&world, "r-paused").await;
    let hooks = Hooks::new();
    hooks.pause_at(Point::ReserveEntry);
    let executor = hooked(&world, &hooks);
    let run = executor.execute_next();
    tokio::pin!(run);
    tokio::select! {
        end = &mut run => panic!("did not pause: {end:?}"),
        () = hooks.reached.notified() => {}
    }
    let lost = racing.run_lost(&world, "r-lost").await;
    let (end, stored) = finish_while_joining(&world, &racing, lost, async {
        hooks.resume.notify_one();
        run.await
    })
    .await;
    let end = end.expect("execute").expect("an accepted call");
    assert_joined(&world, paused, &end, &stored).await;
}
