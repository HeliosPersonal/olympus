//! A process that stops between two steps of a write: recovery ends in the same branch, pull
//! request or CI run.

use std::io::Write;

use olympus_domain::tools::{OperationRole, write_target};
use serde_json::json;
use uuid::Uuid;

use crate::{
    support::{
        Case, KINDS, Kind, Point, case, crashed_call, findings, has_operation, operation,
        operation_id, operations, recover, report, restart,
    },
    world::{REPO, World},
};

async fn assert_succeeded(world: &World, case: &Case, id: Uuid) {
    let row = world.call(id).await;
    assert_eq!(row.state, "succeeded", "{:?}", case.kind);
    let stored = operation(world, &case.key(world)).await;
    assert_eq!(stored.state, "confirmed", "{:?}", case.kind);
    assert_eq!(operation_id(world, id).await, Some(stored.id));
    let result = row.result.expect("a result");
    case.assert_result(world, &result);
    assert_eq!(stored.result, Some(result), "{:?}", case.kind);
}

/// Exactly one `pull_request` row per pull request, and one finding of the flagged push.
async fn assert_not_doubled(world: &World, kind: Kind) {
    let rows = match kind {
        Kind::PrOpen | Kind::PrUpdate => 1,
        Kind::Push | Kind::Ci => 0,
    };
    assert_eq!(world.pull_rows().await.len(), rows, "{kind:?}");
    assert_eq!(
        findings(world, "protected_path_change").await.len(),
        1,
        "{kind:?}"
    );
}

#[tokio::test]
async fn key_and_revision_reserved_before_write() {
    for kind in KINDS {
        let world = World::new().await;
        let case = case(&world, kind).await;
        let expected = case.expected_revision(&world);
        let since = world.github.calls().len();
        let (id, _) = crashed_call(&world, &case, Point::WriteEntry).await;

        let row = operation(&world, &case.key(&world)).await;
        assert_eq!(operation_id(&world, id).await, Some(row.id), "{kind:?}");
        assert_eq!(row.state, "dispatched", "{kind:?}");
        assert_eq!(row.count, 1, "{kind:?}");
        assert_eq!(row.kind, kind.row_kind());
        assert_eq!(row.expected.as_deref(), Some(expected.as_str()), "{kind:?}");
        let target = write_target(&case.request(&world, "key"));
        assert_eq!(
            row.request,
            json!({"repository": REPO, "target": target}),
            "{kind:?}"
        );
        assert_eq!(row.blocked_reason, None);
        assert_eq!(case.effects(&world, since), (0, 0), "{kind:?}");
        assert_eq!(world.call(id).await.state, "performing");
    }
}

/// Writes a line of evidence past the capture of the test harness.
fn note(line: std::fmt::Arguments<'_>) {
    writeln!(std::io::stderr(), "{line}").expect("write to stderr");
}

/// Crashes at `point`, then expects nothing before 300 s and one send or none after it.
async fn crash_then_recover(kind: Kind, point: Point, sent: usize, count: i32, applied: usize) {
    let world = World::new().await;
    let case = case(&world, kind).await;
    let since = world.github.calls().len();
    let (id, _) = crashed_call(&world, &case, point).await;
    assert_eq!(case.effects(&world, since).0, applied, "{kind:?}");
    // The evidence of the pull request: what a crash after an accepted push leaves.
    let evidence = point == Point::WriteReturn && kind == Kind::Push;
    if evidence {
        let row = operation(&world, &case.key(&world)).await;
        note(format_args!(
            "after the crash: {} with {} send(s)",
            row.state, row.count
        ));
    }
    let before = if point == Point::ReserveEntry {
        assert!(!has_operation(&world, &case.key(&world)).await);
        assert_eq!(operation_id(&world, id).await, None);
        None
    } else {
        Some(operation(&world, &case.key(&world)).await.id)
    };

    world.advance(299);
    assert_eq!(recover(&world).await, report(0, 0, 0, 0, 0, 0), "{kind:?}");
    world.advance(2);
    assert_eq!(
        recover(&world).await,
        report(1, 1, sent, 0, 0, 0),
        "{kind:?}"
    );

    assert_eq!(case.effects(&world, since), (1, 1), "{kind:?}");
    let row = operation(&world, &case.key(&world)).await;
    assert_eq!(row.count, count, "{kind:?}");
    if let Some(before) = before {
        assert_eq!(row.id, before, "{kind:?}: the same row");
    }
    if evidence {
        note(format_args!(
            "after recovery: {} with {} send(s)",
            row.state, row.count
        ));
        note(format_args!("calls: {:#?}", &world.github.calls()[since..]));
    }
    assert_succeeded(&world, &case, id).await;
    assert_not_doubled(&world, kind).await;
    assert_eq!(recover(&world).await, report(0, 0, 0, 0, 0, 0), "{kind:?}");
}

#[tokio::test]
async fn crash_before_reservation() {
    for kind in KINDS {
        crash_then_recover(kind, Point::ReserveEntry, 1, 1, 0).await;
    }
}

#[tokio::test]
async fn crash_after_reservation() {
    for kind in KINDS {
        crash_then_recover(kind, Point::ReserveReturn, 1, 1, 0).await;
    }
}

#[tokio::test]
async fn crash_after_dispatch_mark() {
    for kind in KINDS {
        crash_then_recover(kind, Point::DispatchReturn, 1, 2, 0).await;
    }
}

#[tokio::test]
async fn crash_after_provider_accepted() {
    for kind in KINDS {
        crash_then_recover(kind, Point::WriteReturn, 0, 1, 1).await;
    }
}

#[tokio::test]
async fn crash_before_completion() {
    for kind in KINDS {
        crash_then_recover(kind, Point::CompleteEntry, 0, 1, 1).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_recoveries_one_effect() {
    let world = World::new().await;
    let case = case(&world, Kind::Push).await;
    let since = world.github.calls().len();
    let (id, _) = crashed_call(&world, &case, Point::ReserveReturn).await;
    world.advance(301);

    let (first, second) = (restart(&world), restart(&world));
    let (a, b) = tokio::join!(first.recover(10), second.recover(10));
    let (a, b) = (a.expect("recover"), b.expect("recover"));
    assert_eq!(a.examined + b.examined, 1, "{a:?} {b:?}");
    assert_eq!(a.sent + b.sent, 1, "{a:?} {b:?}");
    assert_eq!(a.errors + b.errors, 0, "{a:?} {b:?}");
    assert_eq!(case.effects(&world, since), (1, 1));
    let rows = operations(&world).await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].count, 1);
    assert_succeeded(&world, &case, id).await;
    let pushes = world.history("tool.operation.succeeded").await;
    assert_eq!(pushes.len(), 1);
    assert_eq!(pushes[0].1["role"], OperationRole::Developer.as_str());
}
