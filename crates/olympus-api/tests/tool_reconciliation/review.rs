//! The review clarifications of T6: step receipts, the head of `ci_start`, joins of older
//! pushes and rows that `recover` cannot handle.

use std::sync::atomic::Ordering;

use olympus_app::tools::{CallEnd, RecoverReport, Submission};
use olympus_domain::{
    storage::claims::ClaimRef,
    tools::{Operation, OperationRole, ToolDenied, ToolGrant},
};
use olympus_postgres::workflow::receipts::{
    CommitOutcome, FailureClass, StepReceipt, StepResult, commit_result,
};
use olympus_testkit::github::Endpoint;
use serde_json::json;
use uuid::Uuid;

use crate::{
    support::{
        Case, Hooks, Kind, Point, assert_finding, case, crashed_call, findings, hooked, operation,
        operations, pr_open, push_to, recover, report,
    },
    world::{World, actor, end_id},
};

async fn admin(world: &World, sql: &str) {
    sqlx::raw_sql(sql)
        .execute(&world.db.admin)
        .await
        .expect("admin statement");
}

/// Makes the step of `claim` an operation step of a graph without edges, so that a receipt of
/// it settles.
async fn operation_step(world: &World, step: Uuid) {
    admin(
        world,
        "ALTER TABLE olympus.workflow_revision DISABLE TRIGGER forbid_mutation; \
         UPDATE olympus.workflow_revision SET graph = \
         '{\"schema_version\":1,\"nodes\":[],\"edges\":[]}'; \
         ALTER TABLE olympus.workflow_revision ENABLE TRIGGER forbid_mutation",
    )
    .await;
    sqlx::query("UPDATE olympus.step SET node_kind = 'operation' WHERE id = $1")
        .bind(step)
        .execute(&world.db.admin)
        .await
        .expect("make an operation step");
}

#[tokio::test]
async fn receipt_leaves_a_tool_operation_unchanged() {
    let results = [
        (StepResult::Succeeded, "confirmed"),
        (
            StepResult::Failed {
                class: FailureClass::Permanent,
                message: "the step failed".to_owned(),
            },
            "failed",
        ),
    ];
    for (result, core_state) in results {
        let world = World::new().await;
        let case = case(&world, Kind::Ci).await;
        let (id, _) = crashed_call(&world, &case, Point::ReserveReturn).await;
        let claim = &world.integration;
        operation_step(&world, claim.step_id.as_uuid()).await;
        // A reservation of rust-core for the same step still ends with the receipt.
        sqlx::query(
            "INSERT INTO olympus.operation (id,project_id,run_id,step_id,operation_key,kind,\
             state,request,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,'core','other','reserved','{}',$5,$5)",
        )
        .bind(Uuid::now_v7())
        .bind(world.project().as_uuid())
        .bind(claim.run_id.as_uuid())
        .bind(claim.step_id.as_uuid())
        .bind(world.now())
        .execute(&world.db.admin)
        .await
        .expect("reserve as rust-core does");
        let tool = operation(&world, &case.key(&world)).await;
        assert_eq!(tool.state, "reserved");
        let call = world.call(id).await;

        let receipt = StepReceipt {
            claim: ClaimRef {
                step_id: claim.step_id,
                fencing_token: claim.fencing_token,
            },
            result,
            artifacts: Vec::new(),
            detail: json!({"from": "receipt"}),
        };
        let outcome = commit_result(&world.db.app, world.clock.as_ref(), &actor(), receipt)
            .await
            .expect("commit the receipt");
        assert!(
            matches!(outcome, CommitOutcome::Committed { .. }),
            "{outcome:?}"
        );

        assert_eq!(operation(&world, "core").await.state, core_state);
        assert_eq!(
            operation(&world, &case.key(&world)).await,
            tool,
            "{core_state} receipt"
        );
        assert_eq!(world.call(id).await, call, "{core_state} receipt");
    }
}

/// An integration push of a commit that holds the first composed head and new developer work.
async fn newer_head(world: &World, first: &str) -> String {
    let developer = world
        .work(OperationRole::Developer, &[("AGENTS.md", "other rules\n")])
        .await;
    world.compose(first, &developer)
}

fn dispatches_since(world: &World, since: usize) -> usize {
    world.github.calls()[since..]
        .iter()
        .filter(|call| call.endpoint == Endpoint::Dispatch)
        .count()
}

async fn assert_diverged(world: &World, case: &Case, id: Uuid, sends: i32) {
    let row = operation(world, &case.key(world)).await;
    assert_eq!((row.state.as_str(), row.count), ("failed", sends));
    assert_eq!(
        row.blocked_reason.as_deref(),
        Some("external_state_diverged")
    );
    let call = world.call(id).await;
    assert_eq!(call.state, "failed");
    assert_eq!(
        call.result,
        Some(json!({"failure": "external_state_diverged"}))
    );
    assert_finding(world, case, "external_state_diverged").await;
    assert!(world.github.dispatches().is_empty());
}

#[tokio::test]
async fn ci_of_a_superseded_head_is_blocked_before_the_first_send() {
    // The first attempt, held between its reservation and its send.
    let world = World::new().await;
    let held = case(&world, Kind::Ci).await;
    let id = held.accept(&world, "r-1").await;
    let since = world.github.calls().len();
    let hooks = Hooks::new();
    hooks.pause_at(Point::ReserveReturn);
    let executor = hooked(&world, &hooks);
    let run = executor.execute_next();
    tokio::pin!(run);
    tokio::select! {
        end = &mut run => panic!("did not pause: {end:?}"),
        () = hooks.reached.notified() => {}
    }
    let newer = newer_head(&world, &held.head).await;
    world.push(&held.grant, "push-newer", &newer).await;
    hooks.resume.notify_one();
    let end = run.await.expect("execute").expect("an accepted call");
    assert_eq!(
        end,
        CallEnd::Failed {
            id,
            reason: "external_state_diverged"
        }
    );
    assert_eq!(dispatches_since(&world, since), 0);
    assert_diverged(&world, &held, id, 0).await;

    // Recovery of a reservation that was never sent.
    let world = World::new().await;
    let reserved = case(&world, Kind::Ci).await;
    let (id, _) = crashed_call(&world, &reserved, Point::ReserveReturn).await;
    let since = world.github.calls().len();
    let newer = newer_head(&world, &reserved.head).await;
    world.push(&reserved.grant, "push-newer", &newer).await;
    world.advance(301);
    assert_eq!(recover(&world).await, report(1, 0, 0, 1, 0, 0));
    assert_eq!(dispatches_since(&world, since), 0);
    assert_diverged(&world, &reserved, id, 0).await;
}

#[tokio::test]
async fn ci_of_a_superseded_head_is_blocked_before_the_second_send() {
    let world = World::new().await;
    let case = case(&world, Kind::Ci).await;
    let id = case.run_unapplied(&world, "r-1").await;
    let since = world.github.calls().len();
    let newer = newer_head(&world, &case.head).await;
    world.push(&case.grant, "push-newer", &newer).await;
    world.advance(61);
    assert_eq!(recover(&world).await, report(1, 0, 0, 1, 0, 0));
    assert_eq!(dispatches_since(&world, since), 0);
    assert_diverged(&world, &case, id, 1).await;
}

fn ci_start(head: &str) -> Operation {
    Operation::CiStart {
        workflow: "ci.yml".to_owned(),
        head_sha: head.to_owned(),
    }
}

async fn assert_newest_push(world: &World, grant: &ToolGrant, older: &str, newer: &str) {
    let open = world.request(grant, "open", pr_open("Add the widget"));
    world.succeed(OperationRole::Integration, open).await;
    let row = world.pull_row(7).await;
    assert_eq!(row.head_sha, newer);
    assert_eq!(row.flagged_head_sha, newer);
    assert_eq!(row.flagged_paths, ["AGENTS.md", "Dockerfile"]);

    let request = world.request(grant, "ci-older", ci_start(older));
    assert_eq!(
        world.submit(OperationRole::Integration, request).await,
        Submission::Denied(ToolDenied::HeadNotPushed)
    );
    let request = world.request(grant, "ci-newer", ci_start(newer));
    let result = world.succeed(OperationRole::Integration, request).await;
    assert_eq!(result["workflow_run_id"], json!(1001));
    assert_eq!(world.github.dispatches()[0].inputs["source_sha"], newer);
}

#[tokio::test]
async fn joining_an_older_push_keeps_the_newest_head_and_flags() {
    let world = World::new().await;
    // The integration push of the first composed head, with `Dockerfile` flagged.
    let first = case(&world, Kind::Ci).await;
    let older = first.head.clone();
    let grant = first.grant.clone();

    // A second call of that push passes its checks and waits before its join.
    let again = world.request(&grant, "push-again", push_to(&older));
    let id = world.accept(OperationRole::Integration, again).await;
    let hooks = Hooks::new();
    hooks.pause_at(Point::JoinEntry);
    let executor = hooked(&world, &hooks);
    let run = executor.execute_next();
    tokio::pin!(run);
    tokio::select! {
        end = &mut run => panic!("did not pause: {end:?}"),
        () = hooks.reached.notified() => {}
    }
    let newer = newer_head(&world, &older).await;
    world.push(&grant, "push-newer", &newer).await;
    world.advance(1);
    hooks.resume.notify_one();
    let end = run.await.expect("execute").expect("an accepted call");
    assert!(matches!(end, CallEnd::Succeeded { .. }), "{end:?}");
    assert_eq!(end_id(&end), id);
    assert_eq!(
        world.call(id).await.result.expect("a result")["sha"],
        json!(older)
    );

    assert_newest_push(&world, &grant, &older, &newer).await;
}

/// Accepts and runs a push of the QA role.
async fn qa_push(
    world: &World,
    grant: &ToolGrant,
    request_id: &str,
    head: &str,
) -> (Uuid, CallEnd) {
    let request = world.request(grant, request_id, push_to(head));
    let id = world.accept(OperationRole::Qa, request).await;
    let end = world.execute().await;
    assert_eq!(end_id(&end), id);
    (id, end)
}

async fn corrupt(world: &World, id: Uuid) {
    sqlx::query("UPDATE olympus.tool_call SET request = '{\"broken\":true}' WHERE id = $1")
        .bind(id)
        .execute(&world.db.admin)
        .await
        .expect("corrupt a request");
}

/// `recover` while `changes` of the worktree repository always fails, so a push that has to be
/// sent again cannot be prepared.
async fn recover_failing(world: &World) -> RecoverReport {
    let hooks = Hooks::new();
    hooks.fail_changes.store(true, Ordering::SeqCst);
    hooked(world, &hooks).recover(10).await.expect("recover")
}

#[tokio::test]
async fn broken_rows_do_not_stop_recovery() {
    let world = World::new().await;
    let qa = OperationRole::Qa;
    let qa_grant = world.grant(qa).await;

    // The oldest rows cannot be decoded: one with an operation and one without.
    let head = world.work(qa, &[("tests/acceptance/a.rs", "// a\n")]).await;
    world.github.fail_next(Endpoint::Push, 500);
    let (linked, end) = qa_push(&world, &qa_grant, "q-1", &head).await;
    assert!(matches!(end, CallEnd::Unknown { .. }), "{end:?}");
    corrupt(&world, linked).await;
    world.advance(1);

    let head = world.work(qa, &[("tests/acceptance/b.rs", "// b\n")]).await;
    let request = world.request(&qa_grant, "q-2", push_to(&head));
    let unlinked = world.accept(qa, request).await;
    let stopped = Hooks::new();
    stopped.stop_at(Point::ReserveEntry);
    let executor = hooked(&world, &stopped);
    tokio::select! {
        end = executor.execute_next() => panic!("did not stop: {end:?}"),
        () = stopped.reached.notified() => {}
    }
    corrupt(&world, unlinked).await;
    world.advance(1);

    // Then a push that fails at its preparation, then an opening that only needs a read.
    let developer = OperationRole::Developer;
    let grant = world.grant(developer).await;
    let first = world.work(developer, &[("src/a.rs", "// a\n")]).await;
    world.push(&grant, "d-push", &first).await;
    let second = world.work(developer, &[("src/b.rs", "// b\n")]).await;
    let failing = Case {
        kind: Kind::Push,
        grant: grant.clone(),
        operation: push_to(&second),
        head: second,
    };
    let failing_id = failing.run_unapplied(&world, "d-fail").await;
    world.advance(1);
    let healthy = Case {
        kind: Kind::PrOpen,
        grant,
        operation: pr_open("Add the widget"),
        head: first,
    };
    let healthy_id = healthy.run_lost(&world, "d-open").await;

    world.advance(301);
    assert_eq!(
        recover_failing(&world).await,
        RecoverReport {
            errors: 3,
            ..report(4, 1, 0, 0, 0, 0)
        }
    );
    assert_eq!(world.call(healthy_id).await.state, "succeeded");
    for id in [linked, unlinked, failing_id] {
        let state: String = sqlx::query_scalar("SELECT state FROM olympus.tool_call WHERE id = $1")
            .bind(id)
            .fetch_one(&world.db.admin)
            .await
            .expect("read the state");
        assert_eq!(state, "performing");
    }
    assert!(
        operations(&world)
            .await
            .iter()
            .all(|row| row.blocked_reason.is_none())
    );
    assert!(findings(&world, "reconcile_unverifiable").await.is_empty());

    // Each is deferred by 300 s, the rows that cannot be decoded too.
    assert_eq!(recover_failing(&world).await, report(0, 0, 0, 0, 0, 0));
    world.advance(299);
    assert_eq!(recover_failing(&world).await, report(0, 0, 0, 0, 0, 0));
    world.advance(2);
    assert_eq!(
        recover_failing(&world).await,
        RecoverReport {
            errors: 3,
            ..report(3, 0, 0, 0, 0, 0)
        }
    );
}
