//! AC-08: a confirmed finding is attached to the observation, and a closed finding is never rewritten.

use olympus_app::release::observe::{ReleaseObservations, SampleKind};
use olympus_domain::clock::Clock;
use uuid::Uuid;

use super::support::{POD_SERIES, after, digest, ends_at, restart_finding_signal, sample, world};
use olympus_domain::release::observe::ObservationStatus;

#[tokio::test]
async fn restart_value_two_attaches_finding_before_end() {
    let world = world().await;
    let run = world.prepare("FIND-1").await;
    let deployed = world.deploy(run, &digest(), "501").await;
    let start = world.clock.now();
    world.report(&deployed, start).await;

    restart_finding_signal(&world, run, start).await;
    let id = world.observation_of(run).await;
    let status = world
        .observations
        .evaluate(id, false)
        .await
        .expect("evaluate before the end");
    assert!(matches!(status, ObservationStatus::Finding), "{status:?}");

    let view = world.view(run).await;
    assert_eq!(view.status, "finding");
    assert_eq!(view.status_reason, None);
    assert!(view.closed_at.is_some());
    let finding: Uuid = view.finding_id.expect("the finding is attached");
    let (kind, severity, observation): (String, String, String) = sqlx::query_as(
        "SELECT kind, severity::text, detail->>'observation_id' FROM olympus.finding WHERE id = $1",
    )
    .bind(finding)
    .fetch_one(&world.db.admin)
    .await
    .expect("read the finding");
    assert_eq!(kind, "release_regression");
    assert_eq!(severity, "blocking");
    assert_eq!(observation, id.to_string());
    assert_eq!(world.count("finding").await, 1);
    assert_eq!(world.history(run, "release.observation.finding").await, 1);
}

#[tokio::test]
async fn restart_value_one_is_not_a_finding() {
    let world = world().await;
    let run = world.prepare("FIND-2").await;
    let deployed = world.deploy(run, &digest(), "502").await;
    let start = world.clock.now();
    world.report(&deployed, start).await;
    let id = world.observation_of(run).await;
    let good = digest();
    world
        .observations
        .ingest(
            id,
            vec![
                sample(
                    SampleKind::Restarts,
                    after(start, 60),
                    0.0,
                    POD_SERIES,
                    Some(good.as_str()),
                ),
                sample(
                    SampleKind::Restarts,
                    after(start, 120),
                    1.0,
                    POD_SERIES,
                    Some(good.as_str()),
                ),
                sample(
                    SampleKind::Restarts,
                    after(start, 180),
                    0.0,
                    POD_SERIES,
                    Some(good.as_str()),
                ),
            ],
        )
        .await
        .expect("ingest the restart counter");
    world.at(after(start, 200));

    let status = world
        .observations
        .evaluate(id, false)
        .await
        .expect("evaluate before the end");
    assert!(matches!(status, ObservationStatus::Observing), "{status:?}");
    let view = world.view(run).await;
    assert_eq!(view.finding_id, None);
    assert_eq!(world.count("finding").await, 0);
}

#[tokio::test]
async fn closed_finding_is_not_overwritten() {
    let world = world().await;
    let run = world.prepare("FIND-3").await;
    let deployed = world.deploy(run, &digest(), "503").await;
    let start = world.clock.now();
    world.report(&deployed, start).await;
    restart_finding_signal(&world, run, start).await;
    let id = world.observation_of(run).await;
    world
        .observations
        .evaluate(id, false)
        .await
        .expect("close with the finding");
    let closed = world.view(run).await;
    let finding = closed.finding_id;

    // Later evidence and the end of the window must not change a closed observation.
    world.at(ends_at(start));
    let later = world
        .observations
        .ingest(
            id,
            vec![sample(
                SampleKind::Generation,
                ends_at(start),
                6.0,
                "",
                None,
            )],
        )
        .await
        .expect("ingest after the close");
    assert_eq!(later.stored, 0, "{later:?}");
    let status = world
        .observations
        .evaluate(id, true)
        .await
        .expect("evaluate a closed observation");
    assert!(matches!(status, ObservationStatus::Finding), "{status:?}");

    let view = world.view(run).await;
    assert_eq!(view.status, "finding");
    assert_eq!(view.status_reason, None);
    assert_eq!(view.closed_at, closed.closed_at);
    assert_eq!(view.finding_id, finding);
    assert_eq!(world.count("finding").await, 1);
    assert_eq!(world.count("release_incident").await, 1);
    assert_eq!(world.history(run, "release.observation.finding").await, 1);
    assert_eq!(world.history(run, "release.observation.unknown").await, 0);
}
