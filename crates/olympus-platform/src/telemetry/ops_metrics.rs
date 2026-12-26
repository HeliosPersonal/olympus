//! The ten operational instruments of AC-14.
//!
//! All instruments are observable and read one shared snapshot: without a snapshot nothing is
//! observed, so no series is exported and the dead-man alert can fire.

use std::sync::{Arc, Mutex, PoisonError};

use olympus_domain::maintenance::OpsSnapshot;
use opentelemetry::{KeyValue, metrics::Meter};

type Latest = Arc<Mutex<Option<OpsSnapshot>>>;
type Points = Vec<(u64, Vec<KeyValue>)>;

#[derive(Debug)]
pub struct OpsMetrics {
    latest: Latest,
}

fn gauge(
    meter: &Meter,
    latest: &Latest,
    name: &'static str,
    unit: &'static str,
    read: fn(&OpsSnapshot) -> Points,
) {
    let latest = latest.clone();
    meter
        .u64_observable_gauge(name)
        .with_unit(unit)
        .with_callback(move |observer| {
            for (value, attributes) in points(&latest, read) {
                observer.observe(value, &attributes);
            }
        })
        .build();
}

fn counter(
    meter: &Meter,
    latest: &Latest,
    name: &'static str,
    unit: &'static str,
    read: fn(&OpsSnapshot) -> Points,
) {
    let latest = latest.clone();
    meter
        .u64_observable_counter(name)
        .with_unit(unit)
        .with_callback(move |observer| {
            for (value, attributes) in points(&latest, read) {
                observer.observe(value, &attributes);
            }
        })
        .build();
}

fn points(latest: &Latest, read: fn(&OpsSnapshot) -> Points) -> Points {
    let latest = latest.lock().unwrap_or_else(PoisonError::into_inner);
    latest.as_ref().map(read).unwrap_or_default()
}

fn one(value: u64) -> Points {
    vec![(value, Vec::new())]
}

fn optional(value: Option<u64>) -> Points {
    value.map(one).unwrap_or_default()
}

fn states<const N: usize>(values: [(&'static str, Option<u64>); N]) -> Points {
    values
        .into_iter()
        .filter_map(|(state, value)| Some((value?, vec![KeyValue::new("state", state)])))
        .collect()
}

impl OpsMetrics {
    pub fn register(meter: &Meter) -> Self {
        let latest = Latest::default();
        gauge(meter, &latest, "olympus.step.ready.age", "s", |s| {
            one(s.ready_step_age_seconds)
        });
        counter(
            meter,
            &latest,
            "olympus.step.lease_expirations",
            "{expiration}",
            |s| one(s.lease_expirations),
        );
        gauge(meter, &latest, "olympus.outbox.pending.age", "s", |s| {
            one(s.outbox_pending_age_seconds)
        });
        counter(meter, &latest, "olympus.job.outcomes", "{job}", |s| {
            s.job_outcomes
                .iter()
                .map(|(outcome, jobs)| (*jobs, vec![KeyValue::new("outcome", outcome.clone())]))
                .collect()
        });
        gauge(meter, &latest, "olympus.step.quota_parked", "{step}", |s| {
            one(s.quota_parked_steps)
        });
        gauge(
            meter,
            &latest,
            "olympus.db.connections",
            "{connection}",
            |s| {
                states([
                    ("used", Some(s.db_connections_used)),
                    ("limit", Some(s.db_connections_limit)),
                ])
            },
        );
        gauge(meter, &latest, "olympus.artifact.volume.size", "By", |s| {
            states([
                ("used", s.artifact_used_bytes),
                ("capacity", s.artifact_capacity_bytes),
            ])
        });
        gauge(meter, &latest, "olympus.backup.present", "1", |s| {
            optional(s.backup_present.map(u64::from))
        });
        gauge(meter, &latest, "olympus.backup.age", "s", |s| {
            optional(s.backup_age_seconds)
        });
        gauge(meter, &latest, "olympus.orchestrator.tick.age", "s", |s| {
            optional(s.tick_age_seconds)
        });
        Self { latest }
    }

    /// The instruments on the global meter provider that `init_tracing` installs.
    pub fn global() -> Self {
        Self::register(&opentelemetry::global::meter("olympus-orchestrator"))
    }

    /// Replaces the exported values; `None` exports no series.
    pub fn record(&self, snapshot: Option<OpsSnapshot>) {
        *self.latest.lock().unwrap_or_else(PoisonError::into_inner) = snapshot;
    }
}
