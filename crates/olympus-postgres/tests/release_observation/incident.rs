//! AC-08: a confirmed finding creates at most one linked incident task under the policy.

use olympus_app::release::observe::{ReleaseObservations, SampleKind};
use olympus_domain::{clock::Clock, ids::RunId, release::observe::ObservationStatus};
use olympus_postgres::release::observe::PgReleaseObservations;
use olympus_testkit::release::release_digest;
use tokio::task::JoinSet;
use uuid::Uuid;

use super::support::{
    POD_SERIES, World, after, complete_samples, digest, ends_at, restart_finding_signal, sample,
    world,
};

/// The title every incident task carries for the first candidate's generation.
const TITLE: &str = "Incident: constant-learning-production regression at generation 7";

/// The number of incident tasks with the title.
async fn incident_tasks(world: &World) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM olympus.task WHERE title = $1")
        .bind(TITLE)
        .fetch_one(&world.db.admin)
        .await
        .expect("count incident tasks")
}

/// The number of incident notices of an observation.
async fn notices(world: &World, observation: Uuid) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM olympus.outbox WHERE dedupe_key = $1")
        .bind(format!("incident:{observation}"))
        .fetch_one(&world.db.admin)
        .await
        .expect("count incident notices")
}

/// The incident row of an observation, as (task, suppressed reason).
async fn incident_row(world: &World, observation: Uuid) -> (Option<Uuid>, Option<String>) {
    sqlx::query_as(
        "SELECT task_id, suppressed_reason FROM olympus.release_incident WHERE observation_id = $1",
    )
    .bind(observation)
    .fetch_one(&world.db.admin)
    .await
    .expect("read the incident row")
}

/// Cancels a task the way the owner does, without touching the append-only triggers.
async fn cancel_task(world: &World, task: Uuid) {
    let mut tx = world.db.admin.begin().await.expect("begin");
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await
        .expect("disable triggers for the cancel fixture");
    sqlx::query(
        "UPDATE olympus.task SET lifecycle = 'cancelled', queue_position = NULL WHERE id = $1",
    )
    .bind(task)
    .execute(&mut *tx)
    .await
    .expect("cancel the incident task");
    tx.commit().await.expect("commit the cancel");
}

#[tokio::test]
async fn finding_drafts_one_task_and_one_incident_notice() {
    let world = world().await;
    let run = world.prepare("INC-0").await;
    let deployed = world.deploy(run, &digest(), "601").await;
    let start = world.clock.now();
    world.report(&deployed, start).await;
    restart_finding_signal(&world, run, start).await;
    let id = world.observation_of(run).await;
    world
        .observations
        .evaluate(id, false)
        .await
        .expect("evaluate the finding");

    let view = world.view(run).await;
    let task = view.incident_task_id.expect("a draft incident task");
    let (lifecycle, brief): (String, String) =
        sqlx::query_as("SELECT lifecycle::text, brief::text FROM olympus.task WHERE id = $1")
            .bind(task)
            .fetch_one(&world.db.admin)
            .await
            .expect("read the incident task");
    assert_eq!(lifecycle, "draft");
    assert!(brief.contains(&id.to_string()), "{brief}");
    assert!(brief.contains(&digest()), "{brief}");
    assert!(
        brief.contains("Root cause identified and fixed or rollback proposed"),
        "{brief}"
    );
    assert_eq!(incident_tasks(&world).await, 1);

    assert_eq!(incident_row(&world, id).await, (Some(task), None));
    assert_eq!(notices(&world, id).await, 1);
    let (kind, priority, payload): (String, String, String) = sqlx::query_as(
        "SELECT kind, priority, payload::text FROM olympus.outbox WHERE dedupe_key = $1",
    )
    .bind(format!("incident:{id}"))
    .fetch_one(&world.db.admin)
    .await
    .expect("read the notice");
    assert_eq!(kind, "incident");
    assert_eq!(priority, "high");
    assert!(
        payload.contains("constant-learning-production generation 7: restarts"),
        "{payload}"
    );
    assert!(payload.contains(TITLE), "{payload}");
}

#[tokio::test]
async fn repeated_and_concurrent_evaluate_add_nothing() {
    let world = world().await;
    let run = world.prepare("INC-R").await;
    let deployed = world.deploy(run, &digest(), "602").await;
    let start = world.clock.now();
    world.report(&deployed, start).await;
    restart_finding_signal(&world, run, start).await;
    let id = world.observation_of(run).await;

    // Four evaluators race on the same open window.
    let mut evaluators = JoinSet::new();
    for _ in 0..4 {
        let port = PgReleaseObservations::new(world.db.app.clone(), world.clock.clone());
        evaluators.spawn(async move { port.evaluate(id, false).await });
    }
    while let Some(joined) = evaluators.join_next().await {
        let status = joined.expect("join").expect("evaluate");
        assert!(matches!(status, ObservationStatus::Finding), "{status:?}");
    }

    // Repeats after the close change nothing either.
    world.at(ends_at(start));
    for _ in 0..2 {
        world
            .observations
            .evaluate(id, false)
            .await
            .expect("repeat the evaluate");
    }
    assert_eq!(world.count("finding").await, 1);
    assert_eq!(incident_tasks(&world).await, 1);
    assert_eq!(notices(&world, id).await, 1);
    assert_eq!(world.count("release_incident").await, 1);
    assert_eq!(world.history(run, "release.observation.finding").await, 1);
}

/// Deploys a run with a new digest, reports it and returns its observation id after the finding
/// signal of `start + 200` seconds is evaluated.
async fn finding_on(world: &World, run: RunId, key: char, workflow: &str) -> Uuid {
    let deployed = world.deploy(run, &release_digest(key), workflow).await;
    let start = world.clock.now();
    world.report(&deployed, start).await;
    let id = world.observation_of(run).await;
    let good = release_digest(key);
    world
        .observations
        .ingest(
            id,
            vec![sample(
                SampleKind::Restarts,
                after(start, 120),
                2.0,
                POD_SERIES,
                Some(good.as_str()),
            )],
        )
        .await
        .expect("ingest the restart counter");
    world.at(after(start, 200));
    world
        .observations
        .evaluate(id, false)
        .await
        .expect("evaluate the finding");
    id
}

#[tokio::test]
async fn open_incident_suppresses_second_task_but_notifies() {
    let world = world().await;
    let first = world.prepare("INC-S1").await;
    let second = world.prepare("INC-S2").await;
    let first_id = finding_on(&world, first, '1', "701").await;
    let second_id = finding_on(&world, second, '2', "702").await;

    assert_eq!(incident_row(&world, first_id).await.1, None);
    assert_eq!(
        incident_row(&world, second_id).await,
        (None, Some("open_incident_exists".into()))
    );
    assert_eq!(world.count("finding").await, 2);
    assert_eq!(incident_tasks(&world).await, 1);
    assert_eq!(notices(&world, second_id).await, 1);
    assert_eq!(world.view(second).await.incident_task_id, None);
}

#[tokio::test]
async fn cancelled_incident_allows_new_task() {
    let world = world().await;
    let first = world.prepare("INC-C1").await;
    let second = world.prepare("INC-C2").await;
    let first_id = finding_on(&world, first, '1', "801").await;
    let (task, _) = incident_row(&world, first_id).await;
    cancel_task(&world, task.expect("the first incident task")).await;

    let second_id = finding_on(&world, second, '2', "802").await;
    let (second_task, suppressed) = incident_row(&world, second_id).await;
    assert!(
        second_task.is_some(),
        "a cancelled incident must not suppress"
    );
    assert_eq!(suppressed, None);
    assert_eq!(incident_tasks(&world).await, 2);
}

#[tokio::test]
async fn healthy_and_unknown_create_nothing() {
    let world = world().await;
    let healthy = world.prepare("INC-H").await;
    let unknown = world.prepare("INC-U").await;

    let deployed = world.deploy(healthy, &digest(), "901").await;
    let start = world.clock.now();
    world.report(&deployed, start).await;
    let healthy_id = world.observation_of(healthy).await;
    world
        .observations
        .ingest(healthy_id, complete_samples(ends_at(start), &digest()))
        .await
        .expect("ingest complete signals");
    world.at(ends_at(start));
    let status = world
        .observations
        .evaluate(healthy_id, false)
        .await
        .expect("close healthy");
    assert!(matches!(status, ObservationStatus::Healthy), "{status:?}");

    let deployed = world.deploy(unknown, &release_digest('2'), "902").await;
    let start = world.clock.now();
    world.report(&deployed, start).await;
    let unknown_id = world.observation_of(unknown).await;
    world.at(ends_at(start));
    let status = world
        .observations
        .evaluate(unknown_id, false)
        .await
        .expect("close unknown");
    assert!(matches!(status, ObservationStatus::Unknown), "{status:?}");

    assert_eq!(world.view(healthy).await.status, "healthy");
    assert_eq!(world.view(unknown).await.status, "unknown");
    assert_eq!(world.count("finding").await, 0);
    assert_eq!(world.count("release_incident").await, 0);
    assert_eq!(incident_tasks(&world).await, 0);
    assert_eq!(notices(&world, healthy_id).await, 0);
    assert_eq!(notices(&world, unknown_id).await, 0);
    assert_eq!(
        world.history(healthy, "release.observation.healthy").await,
        1
    );
    assert_eq!(
        world.history(unknown, "release.observation.unknown").await,
        1
    );
}
