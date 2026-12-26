//! The loop that observes confirmed rollouts.

use std::{convert::Infallible, sync::Arc, time::Duration};

use olympus_app::{
    reads::ReadError,
    release::observe::{
        ObservationSource, ObservationStatus, OpenObservation, ReleaseObservations, SourceQuery,
    },
};
use olympus_domain::clock::{Clock, SharedClock};
use tokio::time::MissedTickBehavior;

const POLL_EVERY: Duration = Duration::from_secs(60);

/// What the loop needs. Without a source every window ends unknown.
pub struct Observation {
    pub observations: Arc<dyn ReleaseObservations>,
    pub source: Option<Arc<dyn ObservationSource>>,
    pub clock: SharedClock,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct TickReport {
    pub processed: u32,
    pub closed: u32,
}

/// Reads the signals of one window, stores them and evaluates it.
async fn observe(
    observations: &dyn ReleaseObservations,
    source: Option<&dyn ObservationSource>,
    clock: &dyn Clock,
    open: OpenObservation,
) -> Result<ObservationStatus, ReadError> {
    let id = open.id;
    let query = SourceQuery {
        namespace: open.namespace,
        deployment: open.deployment,
        since: open.window_start,
        until: clock.now().min(open.ends_at),
    };
    let fetched = match source {
        Some(source) => source
            .fetch(&query)
            .await
            .inspect_err(|error| tracing::warn!(%error, %id, "cannot read the release signals"))
            .ok(),
        None => None,
    };
    let failed = fetched.is_none();
    if let Some(samples) = fetched {
        observations.ingest(id, samples).await?;
    }
    observations.evaluate(id, failed).await
}

/// Processes every open observation once, then prepares the due rollbacks. A failing one does not stop the others.
pub async fn tick(
    observations: &dyn ReleaseObservations,
    source: Option<&dyn ObservationSource>,
    clock: &dyn Clock,
) -> Result<TickReport, ReadError> {
    let mut report = TickReport::default();
    for open in observations.open().await? {
        let id = open.id;
        report.processed += 1;
        match observe(observations, source, clock, open).await {
            Ok(ObservationStatus::Observing) => {}
            Ok(_) => report.closed += 1,
            Err(error) => tracing::error!(%error, %id, "cannot observe a release"),
        }
    }
    if let Err(error) = observations.prepare_rollbacks().await {
        tracing::error!(%error, "cannot prepare the rollbacks");
    }
    Ok(report)
}

/// Ticks until the future is dropped. A failure never ends the loop.
pub async fn run(observation: Observation) -> Infallible {
    let mut interval = tokio::time::interval(POLL_EVERY);
    interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        interval.tick().await;
        let source = observation.source.as_deref();
        let ticked = tick(
            observation.observations.as_ref(),
            source,
            observation.clock.as_ref(),
        )
        .await;
        if let Err(error) = ticked {
            tracing::error!(%error, "cannot list the open observations");
        }
    }
}
