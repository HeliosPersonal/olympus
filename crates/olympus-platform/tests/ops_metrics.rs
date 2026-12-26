// reason: test code may read the repository files
#![allow(clippy::disallowed_methods)]
//! Operational metrics of AC-14 export over OTLP, and the published file that names them (T14).
//! Each test builds its own meter provider and in-memory exporter; no global state is installed.

use std::collections::BTreeMap;
use std::path::PathBuf;

use olympus_domain::maintenance::OpsSnapshot;
use olympus_platform::telemetry::ops_metrics::OpsMetrics;
use opentelemetry::metrics::MeterProvider as _;
use opentelemetry_sdk::metrics::data::{AggregatedMetrics, Metric, MetricData};
use opentelemetry_sdk::metrics::{InMemoryMetricExporter, PeriodicReader, SdkMeterProvider};
use serde_json::{Value, json};

/// The ten instruments of AC-14, with their units.
const INSTRUMENTS: [(&str, &str); 10] = [
    ("olympus.step.ready.age", "s"),
    ("olympus.step.lease_expirations", "{expiration}"),
    ("olympus.outbox.pending.age", "s"),
    ("olympus.job.outcomes", "{job}"),
    ("olympus.step.quota_parked", "{step}"),
    ("olympus.db.connections", "{connection}"),
    ("olympus.artifact.volume.size", "By"),
    ("olympus.backup.present", "1"),
    ("olympus.backup.age", "s"),
    ("olympus.orchestrator.tick.age", "s"),
];

/// One published alert: name, series, the numbers its condition must carry in order, `for`, severity.
struct Alert {
    name: &'static str,
    series: &'static str,
    numbers: &'static [&'static str],
    for_seconds: u64,
    severity: &'static str,
}

const ALERTS: [Alert; 12] = [
    Alert {
        name: "OlympusOrchestratorDown",
        series: "olympus_orchestrator_tick_age",
        numbers: &[],
        for_seconds: 300,
        severity: "critical",
    },
    Alert {
        name: "OlympusSchedulerStalled",
        series: "olympus_orchestrator_tick_age",
        numbers: &["180"],
        for_seconds: 120,
        severity: "critical",
    },
    Alert {
        name: "OlympusQueueStalled",
        series: "olympus_step_ready_age",
        numbers: &["900"],
        for_seconds: 300,
        severity: "critical",
    },
    Alert {
        name: "OlympusLeaseExpiries",
        series: "olympus_step_lease_expirations",
        numbers: &["900", "3"],
        for_seconds: 0,
        severity: "warning",
    },
    Alert {
        name: "OlympusOutboxStale",
        series: "olympus_outbox_pending_age",
        numbers: &["300"],
        for_seconds: 120,
        severity: "warning",
    },
    Alert {
        name: "OlympusJobFailures",
        series: "olympus_job_outcomes",
        numbers: &["1800", "5"],
        for_seconds: 0,
        severity: "warning",
    },
    Alert {
        name: "OlympusQuotaParked",
        series: "olympus_step_quota_parked",
        numbers: &["0"],
        for_seconds: 1800,
        severity: "warning",
    },
    Alert {
        name: "OlympusDbConnectionsHigh",
        series: "olympus_db_connections",
        numbers: &["0.9"],
        for_seconds: 300,
        severity: "warning",
    },
    Alert {
        name: "OlympusArtifactVolumeHigh",
        series: "olympus_artifact_volume_size",
        numbers: &["0.85"],
        for_seconds: 600,
        severity: "warning",
    },
    Alert {
        name: "OlympusArtifactVolumeFull",
        series: "olympus_artifact_volume_size",
        numbers: &["0.95"],
        for_seconds: 60,
        severity: "critical",
    },
    Alert {
        name: "OlympusBackupStale",
        series: "olympus_backup_age",
        numbers: &["90000"],
        for_seconds: 0,
        severity: "critical",
    },
    Alert {
        name: "OlympusBackupMissing",
        series: "olympus_backup_present",
        numbers: &["0"],
        for_seconds: 300,
        severity: "critical",
    },
];

const CAPACITY_BYTES: u64 = 21_474_836_480;

struct Harness {
    provider: SdkMeterProvider,
    exporter: InMemoryMetricExporter,
    metrics: OpsMetrics,
}

fn harness() -> Harness {
    let exporter = InMemoryMetricExporter::default();
    let provider = SdkMeterProvider::builder()
        .with_reader(PeriodicReader::builder(exporter.clone()).build())
        .build();
    let metrics = OpsMetrics::register(&provider.meter("olympus-orchestrator"));
    Harness {
        provider,
        exporter,
        metrics,
    }
}

/// One exported series: its unit and every data point as (sorted `key=value` labels, value).
#[derive(Debug)]
struct Series {
    unit: String,
    points: Vec<(Vec<String>, f64)>,
}

/// Flushes the provider and returns what this flush exported, keyed by instrument name.
fn export(h: &Harness) -> BTreeMap<String, Series> {
    h.exporter.reset();
    h.provider.force_flush().expect("flush metrics");
    let mut out = BTreeMap::new();
    for resource in h.exporter.get_finished_metrics().expect("finished metrics") {
        for scope in resource.scope_metrics() {
            for metric in scope.metrics() {
                out.insert(
                    metric.name().to_owned(),
                    Series {
                        unit: metric.unit().to_owned(),
                        points: points(metric),
                    },
                );
            }
        }
    }
    out
}

fn points(metric: &Metric) -> Vec<(Vec<String>, f64)> {
    match metric.data() {
        AggregatedMetrics::F64(data) => numbers(data, |v| v),
        AggregatedMetrics::U64(data) => numbers(data, |v| v as f64),
        AggregatedMetrics::I64(data) => numbers(data, |v| v as f64),
    }
}

fn numbers<T: Copy>(data: &MetricData<T>, to_f64: impl Fn(T) -> f64) -> Vec<(Vec<String>, f64)> {
    match data {
        MetricData::Gauge(gauge) => gauge
            .data_points()
            .map(|p| (labels(p.attributes()), to_f64(p.value())))
            .collect(),
        MetricData::Sum(sum) => sum
            .data_points()
            .map(|p| (labels(p.attributes()), to_f64(p.value())))
            .collect(),
        _ => Vec::new(),
    }
}

fn labels<'a>(attributes: impl Iterator<Item = &'a opentelemetry::KeyValue>) -> Vec<String> {
    let mut out: Vec<String> = attributes
        .map(|kv| format!("{}={}", kv.key, kv.value))
        .collect();
    out.sort();
    out
}

/// The value of the one data point of `name` that carries exactly `labels`.
fn value(exported: &BTreeMap<String, Series>, name: &str, labels: &[&str]) -> f64 {
    let series = exported
        .get(name)
        .unwrap_or_else(|| panic!("{name} is not exported"));
    let want: Vec<String> = labels.iter().map(|l| (*l).to_owned()).collect();
    let found: Vec<f64> = series
        .points
        .iter()
        .filter(|(l, _)| *l == want)
        .map(|(_, v)| *v)
        .collect();
    assert_eq!(found.len(), 1, "{name} {labels:?}: {:?}", series.points);
    found[0]
}

fn full_snapshot() -> OpsSnapshot {
    OpsSnapshot {
        ready_step_age_seconds: 120,
        lease_expirations: 3,
        outbox_pending_age_seconds: 90,
        job_outcomes: vec![("succeeded".into(), 2), ("timeout".into(), 1)],
        quota_parked_steps: 1,
        db_connections_used: 4,
        db_connections_limit: 20,
        tick_age_seconds: Some(5),
        artifact_used_bytes: Some(30),
        artifact_capacity_bytes: Some(CAPACITY_BYTES),
        backup_present: Some(true),
        backup_age_seconds: Some(3600),
    }
}

fn repo_file(relative: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("{} must exist: {err}", path.display()));
    serde_json::from_str(&text).expect("valid JSON")
}

fn published() -> Value {
    repo_file("docs/foundation/olympus-metrics.json")
}

/// Numeric tokens of a condition, in order: `over 900 s > 3` gives `900`, `3`.
fn condition_numbers(condition: &str) -> Vec<String> {
    condition
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .filter(|token| !token.is_empty())
        .map(str::to_owned)
        .collect()
}

#[test]
fn snapshot_exports_every_instrument() {
    let h = harness();
    h.metrics.record(Some(full_snapshot()));
    let exported = export(&h);

    for (name, unit) in INSTRUMENTS {
        let series = exported
            .get(name)
            .unwrap_or_else(|| panic!("{name} is not exported"));
        assert_eq!(series.unit, unit, "unit of {name}");
        assert!(!series.points.is_empty(), "{name} has no data point");
    }
    assert_eq!(value(&exported, "olympus.step.ready.age", &[]), 120.0);
    assert_eq!(value(&exported, "olympus.step.lease_expirations", &[]), 3.0);
    assert_eq!(value(&exported, "olympus.outbox.pending.age", &[]), 90.0);
    assert_eq!(
        value(&exported, "olympus.job.outcomes", &["outcome=succeeded"]),
        2.0
    );
    assert_eq!(
        value(&exported, "olympus.job.outcomes", &["outcome=timeout"]),
        1.0
    );
    assert_eq!(value(&exported, "olympus.step.quota_parked", &[]), 1.0);
    assert_eq!(
        value(&exported, "olympus.db.connections", &["state=used"]),
        4.0
    );
    assert_eq!(
        value(&exported, "olympus.db.connections", &["state=limit"]),
        20.0
    );
    assert_eq!(
        value(&exported, "olympus.artifact.volume.size", &["state=used"]),
        30.0
    );
    assert_eq!(
        value(
            &exported,
            "olympus.artifact.volume.size",
            &["state=capacity"]
        ),
        CAPACITY_BYTES as f64
    );
    assert_eq!(value(&exported, "olympus.backup.present", &[]), 1.0);
    assert_eq!(value(&exported, "olympus.backup.age", &[]), 3600.0);
    assert_eq!(value(&exported, "olympus.orchestrator.tick.age", &[]), 5.0);
}

#[test]
fn no_snapshot_exports_no_series() {
    let h = harness();
    h.metrics.record(Some(full_snapshot()));
    let before = export(&h);
    assert!(
        INSTRUMENTS
            .iter()
            .all(|(name, _)| before.get(*name).is_some_and(|s| !s.points.is_empty())),
        "the snapshot must be exported before the test clears it"
    );

    h.metrics.record(None);
    let after = export(&h);
    for (name, _) in INSTRUMENTS {
        assert!(
            after.get(name).is_none_or(|s| s.points.is_empty()),
            "{name} is still exported after record(None): {:?}",
            after.get(name)
        );
    }
}

#[test]
fn published_file_matches_instruments() {
    let h = harness();
    h.metrics.record(Some(full_snapshot()));
    let exported = export(&h);
    let file = published();

    let metrics = file["metrics"].as_array().expect("metrics array");
    assert_eq!(
        metrics.len(),
        INSTRUMENTS.len(),
        "exactly the ten instruments"
    );
    for (name, unit) in INSTRUMENTS {
        let entry = metrics
            .iter()
            .find(|m| m["instrument"] == name)
            .unwrap_or_else(|| panic!("{name} is not published"));
        assert_eq!(
            entry["series"],
            json!(name.replace('.', "_")),
            "series of {name}"
        );
        assert_eq!(entry["unit"], json!(unit), "unit of {name}");
        assert_eq!(
            exported.get(name).map(|s| s.unit.as_str()),
            Some(unit),
            "exported unit of {name}"
        );
    }

    let listed: Vec<&str> = metrics
        .iter()
        .map(|m| m["series"].as_str().expect("series"))
        .collect();
    let alerts = file["alerts"].as_array().expect("alerts array");
    assert_eq!(alerts.len(), ALERTS.len(), "exactly the twelve alerts");
    for alert in alerts {
        let series = alert["series"].as_str().expect("alert series");
        assert!(
            listed.contains(&series),
            "alert series {series} is not a published metric"
        );
    }
    for expected in ALERTS {
        let alert = alerts
            .iter()
            .find(|a| a["name"] == expected.name)
            .unwrap_or_else(|| panic!("{} is not published", expected.name));
        assert_eq!(alert["series"], json!(expected.series), "{}", expected.name);
        assert_eq!(
            alert["for_seconds"],
            json!(expected.for_seconds),
            "{}",
            expected.name
        );
        assert_eq!(
            alert["severity"],
            json!(expected.severity),
            "{}",
            expected.name
        );
        let condition = alert["condition"].as_str().expect("condition");
        assert_eq!(
            condition_numbers(condition),
            expected.numbers,
            "thresholds of {}: {condition}",
            expected.name
        );
    }
}

#[test]
fn dead_man_is_published() {
    let file = published();
    let alert = file["alerts"]
        .as_array()
        .expect("alerts array")
        .iter()
        .find(|a| a["name"] == "OlympusOrchestratorDown")
        .expect("OlympusOrchestratorDown is published");
    assert_eq!(
        alert["condition"],
        json!("absent(olympus_orchestrator_tick_age)")
    );
    assert_eq!(alert["for_seconds"], json!(300));
    assert_eq!(alert["severity"], json!("critical"));

    let h = harness();
    h.metrics.record(Some(full_snapshot()));
    assert!(
        export(&h).contains_key("olympus.orchestrator.tick.age"),
        "the tick age that the dead-man reads is exported"
    );
}

#[test]
fn backup_schedule_is_published() {
    assert_eq!(
        published()["backup"],
        json!({
            "schedule": "0 2 * * *",
            "timezone": "Etc/UTC",
            "rpo_hours": 24,
            "rto_hours": 4
        })
    );
}
