//! AC-08: only signals of the exact deployed generation, digest, target and window are correlated.

use olympus_app::release::observe::{RawSample, ReleaseObservations, SampleKind};
use olympus_domain::clock::Clock;
use olympus_testkit::release::release_digest;

use super::support::{after, digest, ends_at, sample, world};

#[tokio::test]
async fn other_digest_deployment_and_time_are_uncorrelated() {
    let world = world().await;
    let run = world.prepare("INGEST-1").await;
    let deployed = world.deploy(run, &digest(), "301").await;
    let start = world.clock.now();
    world.report(&deployed, start).await;
    let id = world.observation_of(run).await;
    let end = ends_at(start);
    let good = digest();
    let other = release_digest('2');

    let correlated = [
        // The window start and end are inside the window.
        sample(SampleKind::Generation, start, 7.0, "", None),
        sample(SampleKind::Generation, end, 7.0, "", None),
        sample(
            SampleKind::Restarts,
            after(start, 10),
            0.0,
            "pod-a/app",
            Some(good.as_str()),
        ),
    ];
    let uncorrelated = [
        // A restart of another image digest, and one without a digest.
        sample(
            SampleKind::Restarts,
            after(start, 20),
            0.0,
            "pod-a/app",
            Some(other.as_str()),
        ),
        sample(
            SampleKind::Restarts,
            after(start, 20),
            0.0,
            "pod-a/app",
            None,
        ),
        // Another deployment and another namespace.
        RawSample {
            deployment: "constant-learning-canary".into(),
            ..sample(SampleKind::Generation, after(start, 5), 7.0, "", None)
        },
        RawSample {
            namespace: "apps-staging".into(),
            ..sample(SampleKind::Generation, after(start, 5), 7.0, "", None)
        },
        // Before the window and after its end.
        sample(SampleKind::Generation, after(start, -1), 7.0, "", None),
        sample(SampleKind::Generation, after(end, 1), 7.0, "", None),
    ];
    let samples: Vec<RawSample> = correlated.into_iter().chain(uncorrelated).collect();

    let report = world
        .observations
        .ingest(id, samples)
        .await
        .expect("ingest");
    assert_eq!(report.stored, 3, "{report:?}");
    assert_eq!(report.duplicates, 0, "{report:?}");
    assert_eq!(report.uncorrelated, 6, "{report:?}");

    let view = world.view(run).await;
    assert_eq!(view.samples.generation, 2);
    assert_eq!(view.samples.restarts, 1);
    assert_eq!(view.samples.error_ratio, 0);
    assert_eq!(view.newest_sample_at, Some(after(start, 10)));
}

#[tokio::test]
async fn duplicate_samples_are_stored_once() {
    let world = world().await;
    let run = world.prepare("INGEST-2").await;
    let deployed = world.deploy(run, &digest(), "302").await;
    let start = world.clock.now();
    world.report(&deployed, start).await;
    let id = world.observation_of(run).await;
    let at = after(start, 5);

    let first = world
        .observations
        .ingest(
            id,
            vec![
                sample(SampleKind::Generation, at, 7.0, "", None),
                sample(SampleKind::Generation, at, 7.0, "", None),
            ],
        )
        .await
        .expect("ingest twice in one call");
    assert_eq!(first.stored, 1, "{first:?}");
    assert_eq!(first.duplicates, 1, "{first:?}");

    let repeat = world
        .observations
        .ingest(id, vec![sample(SampleKind::Generation, at, 7.0, "", None)])
        .await
        .expect("ingest the repeat");
    assert_eq!(repeat.stored, 0, "{repeat:?}");
    assert_eq!(repeat.duplicates, 1, "{repeat:?}");
    assert_eq!(world.view(run).await.samples.generation, 1);
}

#[tokio::test]
async fn late_samples_before_close_are_counted() {
    let world = world().await;
    let run = world.prepare("INGEST-3").await;
    let deployed = world.deploy(run, &digest(), "303").await;
    let start = world.clock.now();
    world.report(&deployed, start).await;
    let id = world.observation_of(run).await;

    // The signal was observed 100 seconds into the window and arrives after 1000 seconds.
    world.at(after(start, 1000));
    let report = world
        .observations
        .ingest(
            id,
            vec![sample(
                SampleKind::Generation,
                after(start, 100),
                7.0,
                "",
                None,
            )],
        )
        .await
        .expect("ingest the late sample");
    assert_eq!(report.stored, 1, "{report:?}");
    assert_eq!(world.view(run).await.samples.generation, 1);
}

#[tokio::test]
async fn closed_observation_ignores_samples() {
    let world = world().await;
    let run = world.prepare("INGEST-4").await;
    let deployed = world.deploy(run, &digest(), "304").await;
    let start = world.clock.now();
    world.report(&deployed, start).await;
    let id = world.observation_of(run).await;

    world.at(ends_at(start));
    world
        .observations
        .evaluate(id, false)
        .await
        .expect("close the window");
    let report = world
        .observations
        .ingest(
            id,
            vec![sample(
                SampleKind::Generation,
                after(start, 100),
                7.0,
                "",
                None,
            )],
        )
        .await
        .expect("ingest after the close");
    assert_eq!(
        (report.stored, report.duplicates, report.uncorrelated),
        (0, 0, 0)
    );
}
