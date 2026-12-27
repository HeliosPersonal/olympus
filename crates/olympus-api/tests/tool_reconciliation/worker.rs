//! The worker loop runs accepted calls, repairs lost writes and reads due pull requests.

// reason: the test owns the spawned worker and stops it through its handle or its channel.
#![allow(clippy::disallowed_methods)]

use std::{sync::Arc, time::Duration};

use olympus_app::tools::{PullRequestReconciler, RECONCILE_EVERY, ToolWorker, ToolWorkerSettings};
use olympus_domain::tools::OperationRole;
use olympus_postgres::tools::PgPullRequests;
use olympus_testkit::github::Endpoint;
use tokio::{sync::watch, task::JoinHandle};
use uuid::Uuid;

use crate::{
    support::{Case, Hooks, Kind, Point, hooked, pr_open, push_to},
    world::{REPO, World},
};

struct Running {
    handle: JoinHandle<()>,
    stop: watch::Sender<bool>,
}

fn start_worker(world: &World) -> Running {
    let records = Arc::new(PgPullRequests::new(
        world.db.app.clone(),
        world.clock.clone(),
    ));
    let reconciler = PullRequestReconciler::new(
        records,
        world.client(),
        world.clock.clone(),
        RECONCILE_EVERY,
    );
    let settings = ToolWorkerSettings {
        idle: Duration::from_millis(20),
        maintenance_every: Duration::from_millis(50),
        batch: 50,
    };
    let worker = ToolWorker::new(world.executor(), reconciler, settings);
    let (stop, stopped) = watch::channel(false);
    let handle = tokio::spawn(async move { worker.run(stopped).await });
    Running { handle, stop }
}

/// Polls `sql`, which counts rows, until it finds one.
async fn until(world: &World, what: &str, sql: &str) {
    for _ in 0..1000 {
        if world.count(sql).await > 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the worker did not reach: {what}");
}

async fn until_succeeded(world: &World, id: Uuid) {
    let sql =
        format!("SELECT count(*) FROM olympus.tool_call WHERE id = '{id}' AND state = 'succeeded'");
    until(world, "a succeeded call", &sql).await;
}

async fn until_uncertain(world: &World, id: Uuid) {
    let sql = format!(
        "SELECT count(*) FROM olympus.tool_call c JOIN olympus.operation o \
         ON o.id = c.operation_id WHERE c.id = '{id}' AND o.state = 'uncertain'"
    );
    until(world, "an uncertain operation", &sql).await;
}

fn pushes(world: &World) -> usize {
    world
        .github
        .calls()
        .iter()
        .filter(|call| call.endpoint == Endpoint::Push && call.status == 200)
        .count()
}

/// A developer push of new work, accepted for the worker to run.
async fn accept_push(world: &World, case: &mut Case, file: &str) -> Uuid {
    let head = world
        .work(OperationRole::Developer, &[(file, "// work\n")])
        .await;
    case.operation = push_to(&head);
    case.head = head;
    case.accept(world, file.trim_start_matches("src/")).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn worker_executes_and_recovers() {
    let world = World::new().await;
    let mut case = Case {
        kind: Kind::Push,
        grant: world.grant(OperationRole::Developer).await,
        operation: push_to(""),
        head: String::new(),
    };
    let first = start_worker(&world);

    // An accepted call runs.
    let id = accept_push(&world, &mut case, "src/a.rs").await;
    until_succeeded(&world, id).await;
    assert_eq!(pushes(&world), 1);

    // A lost push is confirmed after the settle time.
    world.github.lose_response(Endpoint::Push, 1);
    let id = accept_push(&world, &mut case, "src/b.rs").await;
    until_uncertain(&world, id).await;
    world.advance(61);
    until_succeeded(&world, id).await;
    assert_eq!(pushes(&world), 2);
    assert_eq!(
        world.github.branch_tip(REPO, &world.branch(case.role())),
        Some(case.head.clone())
    );

    // A merge without a webhook is recorded by the scheduled pass.
    let open = Case {
        kind: Kind::PrOpen,
        grant: case.grant.clone(),
        operation: pr_open("Add the widget"),
        head: case.head.clone(),
    };
    let id = open.accept(&world, "open").await;
    until_succeeded(&world, id).await;
    let due = world.now() + RECONCILE_EVERY;
    let sql = format!(
        "SELECT count(*) FROM olympus.pull_request WHERE reconcile_after = '{}'",
        due.to_rfc3339()
    );
    until(&world, "the first read of the pull request", &sql).await;
    world.github.merge(REPO, 7);
    world.advance(300);
    until(
        &world,
        "the merge",
        "SELECT count(*) FROM olympus.pull_request WHERE state = 'merged'",
    )
    .await;
    assert_eq!(world.github.pull_requests(REPO).len(), 1);

    // A second worker recovers what the first one left.
    world.github.lose_response(Endpoint::Push, 1);
    let id = accept_push(&world, &mut case, "src/c.rs").await;
    until_uncertain(&world, id).await;
    first.handle.abort();
    assert!(first.handle.await.is_err_and(|error| error.is_cancelled()));
    let second = start_worker(&world);
    world.advance(61);
    until_succeeded(&world, id).await;
    assert_eq!(pushes(&world), 3);

    second.stop.send(true).expect("the worker listens");
    tokio::time::timeout(Duration::from_secs(1), second.handle)
        .await
        .expect("run returns within 1 s")
        .expect("run does not panic");

    // A worker whose sender is gone also returns.
    let third = start_worker(&world);
    drop(third.stop);
    tokio::time::timeout(Duration::from_secs(1), third.handle)
        .await
        .expect("run returns within 1 s")
        .expect("run does not panic");
}

/// A worker on the wrapped ports of `hooks`, with maintenance only at its start.
fn start_hooked(world: &World, hooks: &Arc<Hooks>) -> Running {
    let records = Arc::new(PgPullRequests::new(
        world.db.app.clone(),
        world.clock.clone(),
    ));
    let reconciler = PullRequestReconciler::new(
        records,
        world.client(),
        world.clock.clone(),
        RECONCILE_EVERY,
    );
    let settings = ToolWorkerSettings {
        idle: Duration::from_millis(20),
        maintenance_every: Duration::from_secs(3600),
        batch: 50,
    };
    let worker = ToolWorker::new(hooked(world, hooks), reconciler, settings);
    let (stop, stopped) = watch::channel(false);
    let handle = tokio::spawn(async move { worker.run(stopped).await });
    Running { handle, stop }
}

async fn state_of(world: &World, id: Uuid) -> String {
    sqlx::query_scalar("SELECT state::text FROM olympus.tool_call WHERE id = $1")
        .bind(id)
        .fetch_one(&world.db.admin)
        .await
        .expect("read the call")
}

/// Stopping waits for the one call in progress and claims no other one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn shutdown_drains_worker() {
    let world = World::new().await;
    let mut case = Case {
        kind: Kind::Push,
        grant: world.grant(OperationRole::Developer).await,
        operation: push_to(""),
        head: String::new(),
    };
    let first = accept_push(&world, &mut case, "src/a.rs").await;
    // A second row, of another role, so that the first one stays current.
    let grant = world.grant(OperationRole::Qa).await;
    let head = world
        .work(OperationRole::Qa, &[("tests/acceptance/b.rs", "// b\n")])
        .await;
    let second = world
        .accept(
            OperationRole::Qa,
            world.request(&grant, "second", push_to(&head)),
        )
        .await;
    let hooks = Hooks::new();
    hooks.pause_at(Point::WriteEntry);
    let worker = start_hooked(&world, &hooks);
    tokio::time::timeout(Duration::from_secs(60), hooks.reached.notified())
        .await
        .expect("the first write starts");

    worker.stop.send(true).expect("the worker listens");
    tokio::task::yield_now().await;
    assert!(
        !worker.handle.is_finished(),
        "the call in progress is awaited"
    );
    hooks.resume.notify_one();
    tokio::time::timeout(Duration::from_secs(60), worker.handle)
        .await
        .expect("the worker returns")
        .expect("no panic");

    assert_eq!(state_of(&world, first).await, "succeeded");
    assert_eq!(state_of(&world, second).await, "accepted");
    assert_eq!(pushes(&world), 1);
}

/// A write whose answer never comes is given up after 600 s, stays unresolved, and is read
/// back by the next process instead of being sent again.
#[tokio::test]
async fn shutdown_timeout_reconciles_uncertain_write() {
    let world = World::new().await;
    let mut case = Case {
        kind: Kind::Push,
        grant: world.grant(OperationRole::Developer).await,
        operation: push_to(""),
        head: String::new(),
    };
    let id = accept_push(&world, &mut case, "src/a.rs").await;
    let hooks = Hooks::new();
    hooks.stop_at(Point::WriteReturn);
    let worker = start_hooked(&world, &hooks);
    tokio::time::timeout(Duration::from_secs(60), hooks.reached.notified())
        .await
        .expect("the write is applied");
    worker.stop.send(true).expect("the worker listens");
    tokio::task::yield_now().await;
    assert!(!worker.handle.is_finished());

    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(601)).await;
    tokio::time::resume();
    tokio::time::timeout(Duration::from_secs(5), worker.handle)
        .await
        .expect("the worker returns before its 610 s deadline")
        .expect("no panic");
    assert_ne!(state_of(&world, id).await, "succeeded");
    assert_eq!(pushes(&world), 1);

    // A write without an answer is read back only after 300 s.
    world.advance(301);
    let restarted = start_worker(&world);
    until_succeeded(&world, id).await;
    assert_eq!(pushes(&world), 1, "the write is not repeated");
    restarted.stop.send(true).expect("the worker listens");
}
