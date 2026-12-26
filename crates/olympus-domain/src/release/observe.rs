//! Pure rules of the observation window that follows a confirmed rollout.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};

/// How long a window stays open after the rollout completed.
pub const WINDOW_SECS: i64 = 1800;
/// A report that arrives later than this after the rollout makes the window a late start.
pub const START_DEADLINE_SECS: i64 = 60;
pub const KSM_MIN_SAMPLES: usize = 3;
pub const INGRESS_MIN_SAMPLES: usize = 10;
pub const KSM_FRESH_SECS: i64 = 660;
pub const INGRESS_FRESH_SECS: i64 = 180;
pub const RESTART_THRESHOLD: f64 = 2.0;
pub const ERROR_RATIO: f64 = 0.05;
pub const CONFIRM_CONSECUTIVE: usize = 3;

const BUCKET_SECS: i64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObservationStatus {
    Observing,
    Healthy,
    Finding,
    Unknown,
}

impl ObservationStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Observing => "observing",
            Self::Healthy => "healthy",
            Self::Finding => "finding",
            Self::Unknown => "unknown",
        }
    }

    /// Only a healthy window passes.
    pub fn passes(self) -> bool {
        self == Self::Healthy
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnknownReason {
    NoSamples,
    StaleSignals,
    InsufficientSamples,
    GenerationChanged,
    SourceUnavailable,
    LateStart,
}

impl UnknownReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NoSamples => "no_samples",
            Self::StaleSignals => "stale_signals",
            Self::InsufficientSamples => "insufficient_samples",
            Self::GenerationChanged => "generation_changed",
            Self::SourceUnavailable => "source_unavailable",
            Self::LateStart => "late_start",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleKind {
    Generation,
    Restarts,
    ErrorRatio,
}

impl SampleKind {
    const ALL: [Self; 3] = [Self::Generation, Self::Restarts, Self::ErrorRatio];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Generation => "generation",
            Self::Restarts => "restarts",
            Self::ErrorRatio => "error_ratio",
        }
    }

    fn fresh_secs(self) -> i64 {
        match self {
            Self::Generation | Self::Restarts => KSM_FRESH_SECS,
            Self::ErrorRatio => INGRESS_FRESH_SECS,
        }
    }

    fn min_samples(self) -> usize {
        match self {
            Self::Generation | Self::Restarts => KSM_MIN_SAMPLES,
            Self::ErrorRatio => INGRESS_MIN_SAMPLES,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub kind: SampleKind,
    pub observed_at: DateTime<Utc>,
    pub value: f64,
}

#[derive(Debug, Clone)]
pub struct Window {
    pub generation: i64,
    pub ends_at: DateTime<Utc>,
    pub late_start: bool,
    pub source_failed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Classification {
    pub status: ObservationStatus,
    pub reason: Option<UnknownReason>,
    pub signals: Vec<SampleKind>,
}

fn status(status: ObservationStatus) -> Classification {
    Classification {
        status,
        reason: None,
        signals: Vec::new(),
    }
}

fn unknown(reason: UnknownReason) -> Classification {
    Classification {
        reason: Some(reason),
        ..status(ObservationStatus::Unknown)
    }
}

/// The signals that confirm a regression.
fn confirmed(samples: &[Sample]) -> Vec<SampleKind> {
    let mut signals = Vec::new();
    if samples
        .iter()
        .any(|s| s.kind == SampleKind::Restarts && s.value >= RESTART_THRESHOLD)
    {
        signals.push(SampleKind::Restarts);
    }
    let mut ratios: Vec<&Sample> = samples
        .iter()
        .filter(|s| s.kind == SampleKind::ErrorRatio)
        .collect();
    ratios.sort_by_key(|s| s.observed_at);
    if ratios
        .windows(CONFIRM_CONSECUTIVE)
        .any(|run| run.iter().all(|s| s.value >= ERROR_RATIO))
    {
        signals.push(SampleKind::ErrorRatio);
    }
    signals
}

fn times(samples: &[Sample], kind: SampleKind) -> BTreeSet<DateTime<Utc>> {
    samples
        .iter()
        .filter(|s| s.kind == kind)
        .map(|s| s.observed_at)
        .collect()
}

/// Classifies a window from its correlated samples. The first matching rule wins.
pub fn classify(window: &Window, samples: &[Sample], now: DateTime<Utc>) -> Classification {
    // The generation is a small integer, so the conversion is exact.
    let generation = window.generation as f64;
    if samples
        .iter()
        .any(|s| s.kind == SampleKind::Generation && s.value != generation)
    {
        return unknown(UnknownReason::GenerationChanged);
    }
    let signals = confirmed(samples);
    if !signals.is_empty() {
        return Classification {
            signals,
            ..status(ObservationStatus::Finding)
        };
    }
    if now < window.ends_at {
        return status(ObservationStatus::Observing);
    }
    if window.late_start {
        return unknown(UnknownReason::LateStart);
    }
    if samples.is_empty() {
        return unknown(if window.source_failed {
            UnknownReason::SourceUnavailable
        } else {
            UnknownReason::NoSamples
        });
    }
    let stale = SampleKind::ALL.into_iter().any(|kind| {
        times(samples, kind)
            .last()
            .is_some_and(|newest| (window.ends_at - *newest).num_seconds() > kind.fresh_secs())
    });
    if stale {
        return unknown(UnknownReason::StaleSignals);
    }
    if SampleKind::ALL
        .into_iter()
        .any(|kind| times(samples, kind).len() < kind.min_samples())
    {
        return unknown(UnknownReason::InsufficientSamples);
    }
    status(ObservationStatus::Healthy)
}

/// Cumulative request counters of one ingress controller pod.
#[derive(Debug, Clone)]
pub struct RequestPoint {
    pub observed_at: DateTime<Utc>,
    pub pod: String,
    pub total: f64,
    pub errors: f64,
}

/// The error ratio per minute, from the increase of the counters of every pod.
pub fn error_ratios(points: &[RequestPoint]) -> Vec<(DateTime<Utc>, f64)> {
    let mut ordered: Vec<&RequestPoint> = points.iter().collect();
    ordered.sort_by(|a, b| (&a.pod, a.observed_at).cmp(&(&b.pod, b.observed_at)));
    let mut buckets: BTreeMap<i64, (f64, f64)> = BTreeMap::new();
    for pair in ordered.windows(2) {
        let (previous, point) = (pair[0], pair[1]);
        if previous.pod != point.pod {
            continue;
        }
        let at = point.observed_at.timestamp();
        let bucket = buckets.entry(at - at.rem_euclid(BUCKET_SECS)).or_default();
        bucket.0 += (point.total - previous.total).max(0.0);
        bucket.1 += (point.errors - previous.errors).max(0.0);
    }
    buckets
        .into_iter()
        // Errors without traffic come from a counter reset: there is nothing to divide by.
        .filter(|(_, (total, errors))| *total > 0.0 || *errors == 0.0)
        .filter_map(|(at, (total, errors))| {
            let ratio = if total > 0.0 { errors / total } else { 0.0 };
            DateTime::from_timestamp(at, 0).map(|at| (at, ratio))
        })
        .collect()
}
