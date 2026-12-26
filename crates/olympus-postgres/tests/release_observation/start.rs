//! AC-08: an approved and confirmed rollout starts one bounded observation, and only that.

use olympus_app::release::{
    approval::{ReportOutcome, ReportRequest},
    observe::ReleaseObservations,
};
use olympus_domain::{clock::Clock, release::observe::ObservationStatus};
use olympus_testkit::release::{release_digest, report_request};

use super::support::{WINDOW_SECS, after, complete_samples, digest, ends_at, world};

#[tokio::test]
async fn confirmed_report_starts_one_observation() {
    let world = world().await;
    let run = world.prepare("OBS-1").await;
    let deployed = world.deploy(run, &digest(), "201").await;
    let rolled = world.clock.now();

    assert!(matches!(
        world.report(&deployed, rolled).await,
        ReportOutcome::Confirmed
    ));

    assert_eq!(world.count("release_observation").await, 1);
    let view = world.view(run).await;
    assert_eq!(view.status, "observing");
    assert_eq!(view.status_reason, None);
    assert_eq!(view.generation, 7);
    assert_eq!(view.image_digest, digest());
    assert_eq!(view.rollout_completed_at, rolled);
    assert_eq!(view.window_start, rolled);
    assert_eq!(view.ends_at, ends_at(rolled));
    assert_eq!(view.closed_at, None);
    assert_eq!(view.finding_id, None);
    assert_eq!(view.incident_task_id, None);
    assert_eq!(world.history(run, "release.observation.started").await, 1);

    let open = world
        .observations
        .open()
        .await
        .expect("list open observations");
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].id, view.id);
}

#[tokio::test]
async fn repeated_report_starts_no_second() {
    let world = world().await;
    let run = world.prepare("OBS-2").await;
    let deployed = world.deploy(run, &digest(), "202").await;
    let rolled = world.clock.now();
    world.report(&deployed, rolled).await;

    let repeat = world.report(&deployed, rolled).await;
    assert!(matches!(repeat, ReportOutcome::Duplicate));
    assert_eq!(world.count("release_observation").await, 1);
    assert_eq!(world.history(run, "release.observation.started").await, 1);
}

#[tokio::test]
async fn failed_report_starts_nothing() {
    let world = world().await;
    let run = world.prepare("OBS-3").await;
    let deployed = world.deploy(run, &digest(), "203").await;
    let rolled = world.clock.now();
    let failed = ReportRequest {
        succeeded: false,
        reason: Some("rollout_failed".into()),
        ..report_request(
            &deployed.operation_key,
            &deployed.workflow_run,
            &deployed.digest,
            rolled,
        )
    };

    let outcome = world.send(failed).await.expect("report the failure");
    assert!(matches!(outcome, ReportOutcome::Failed));
    assert_eq!(world.count("release_observation").await, 0);
    assert_eq!(world.history(run, "release.observation.started").await, 0);
}

#[tokio::test]
async fn report_after_60s_is_late_start_and_ends_unknown() {
    let world = world().await;
    let run = world.prepare("OBS-4").await;
    let deployed = world.deploy(run, &digest(), "204").await;
    let rolled = world.clock.now();
    // The report reaches the orchestrator 61 seconds after the rollout completed.
    world.at(after(rolled, 61));
    assert!(matches!(
        world.report(&deployed, rolled).await,
        ReportOutcome::Confirmed
    ));

    let view = world.view(run).await;
    assert_eq!(view.status_reason.as_deref(), Some("late_start"));

    // Fresh, complete signals still cannot pass a late start.
    let id = world.observation_of(run).await;
    let samples = complete_samples(ends_at(rolled), &digest());
    let report = world
        .observations
        .ingest(id, samples)
        .await
        .expect("ingest the fresh signals");
    assert_eq!(report.stored, 16, "{report:?}");
    world.at(ends_at(rolled));
    let status = world
        .observations
        .evaluate(id, false)
        .await
        .expect("evaluate at the end");
    assert!(matches!(status, ObservationStatus::Unknown), "{status:?}");
    let closed = world.view(run).await;
    assert_eq!(closed.status, "unknown");
    assert_eq!(closed.status_reason.as_deref(), Some("late_start"));
}

#[tokio::test]
async fn window_is_1800_seconds_and_closes_at_end() {
    let world = world().await;
    let run = world.prepare("OBS-5").await;
    let deployed = world.deploy(run, &digest(), "205").await;
    let rolled = world.clock.now();
    world.report(&deployed, rolled).await;

    let view = world.view(run).await;
    assert_eq!(
        (view.ends_at - view.window_start).num_seconds(),
        WINDOW_SECS
    );
    let id = world.observation_of(run).await;

    // Before the end the window stays open, even with a fresh signal present.
    world.at(after(rolled, WINDOW_SECS - 1));
    let status = world
        .observations
        .evaluate(id, false)
        .await
        .expect("evaluate before the end");
    assert!(matches!(status, ObservationStatus::Observing), "{status:?}");
    assert_eq!(world.view(run).await.closed_at, None);

    // At the end, with no samples at all, the window closes unknown and never passes.
    world.at(ends_at(rolled));
    let status = world
        .observations
        .evaluate(id, false)
        .await
        .expect("evaluate at the end");
    assert!(matches!(status, ObservationStatus::Unknown), "{status:?}");
    let closed = world.view(run).await;
    assert_eq!(closed.status_reason.as_deref(), Some("no_samples"));
    assert!(closed.closed_at.is_some());
    assert!(world.observations.open().await.expect("open").is_empty());
}

#[tokio::test]
async fn confirmed_report_closes_other_observing_of_target() {
    let world = world().await;
    let first = world.prepare("OBS-6").await;
    let second = world.prepare("OBS-7").await;
    let one = world.deploy(first, &digest(), "206").await;
    let rolled = world.clock.now();
    world.report(&one, rolled).await;

    // A later release of the same target is confirmed while the first window is still open.
    world.at(after(rolled, 100));
    let two = world.deploy(second, &release_digest('2'), "207").await;
    let confirmed_at = world.clock.now();
    world.report(&two, confirmed_at).await;

    let closed = world.view(first).await;
    assert_eq!(closed.status, "unknown", "{closed:?}");
    assert_eq!(closed.status_reason.as_deref(), Some("generation_changed"));
    assert!(closed.closed_at.is_some());
    assert_eq!(world.view(second).await.status, "observing");
    let open = world
        .observations
        .open()
        .await
        .expect("list open observations");
    assert_eq!(open.len(), 1, "{open:?}");
    assert_eq!(open[0].id, world.observation_of(second).await);
}
