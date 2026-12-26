//! constant-learning-poc T8, AC-08: the pure rules that classify a post-release observation window.

use chrono::{DateTime, Duration, TimeZone, Utc};
use olympus_domain::release::observe::{
    Classification, ObservationStatus, RequestPoint, Sample, SampleKind, UnknownReason, Window,
    classify, error_ratios,
};

/// The generation the window observes.
const GENERATION: i64 = 7;
/// Window end, a fixed instant so the tests never read the wall clock.
fn ends_at() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 26, 12, 30, 0).unwrap()
}

fn window() -> Window {
    Window {
        generation: GENERATION,
        ends_at: ends_at(),
        late_start: false,
        source_failed: false,
    }
}

fn at(seconds_before_end: i64) -> DateTime<Utc> {
    ends_at() - Duration::seconds(seconds_before_end)
}

fn sample(kind: SampleKind, seconds_before_end: i64, value: f64) -> Sample {
    Sample {
        kind,
        observed_at: at(seconds_before_end),
        value,
    }
}

/// Samples that meet every minimum and freshness limit when the window ends.
fn complete_fresh_samples() -> Vec<Sample> {
    let mut samples = Vec::new();
    for seconds in [30, 60, 90] {
        samples.push(sample(SampleKind::Generation, seconds, GENERATION as f64));
    }
    for seconds in [60, 120, 180] {
        samples.push(sample(SampleKind::Restarts, seconds, 0.0));
    }
    for k in 1..=10 {
        samples.push(sample(SampleKind::ErrorRatio, k * 10, 0.0));
    }
    samples
}

fn assert_unknown(result: &Classification, reason: UnknownReason) {
    assert_eq!(result.status, ObservationStatus::Unknown, "{result:?}");
    assert_eq!(result.reason, Some(reason), "{result:?}");
}

#[test]
fn before_end_is_observing() {
    let now = at(1);
    let result = classify(&window(), &complete_fresh_samples(), now);
    assert_eq!(result.status, ObservationStatus::Observing, "{result:?}");
    assert_eq!(result.reason, None);
}

#[test]
fn ksm_660s_is_fresh_661s_is_stale() {
    // Generation and restart samples come from kube-state-metrics, limit 660 s.
    let mut fresh = complete_fresh_samples();
    fresh.retain(|s| s.kind != SampleKind::Generation);
    fresh.extend([660, 700, 800].map(|s| sample(SampleKind::Generation, s, GENERATION as f64)));
    let result = classify(&window(), &fresh, ends_at());
    assert_eq!(result.status, ObservationStatus::Healthy, "{result:?}");

    let mut stale = complete_fresh_samples();
    stale.retain(|s| s.kind != SampleKind::Generation);
    stale.extend([661, 700, 800].map(|s| sample(SampleKind::Generation, s, GENERATION as f64)));
    let result = classify(&window(), &stale, ends_at());
    assert_unknown(&result, UnknownReason::StaleSignals);
}

#[test]
fn ingress_180s_is_fresh_181s_is_stale() {
    // The ingress error ratio is scraped every 60 s, limit 180 s.
    let fresh: Vec<Sample> = [180, 190, 200, 210, 220, 230, 240, 250, 260, 270]
        .map(|s| sample(SampleKind::ErrorRatio, s, 0.0))
        .into_iter()
        .chain(
            complete_fresh_samples()
                .into_iter()
                .filter(|s| s.kind != SampleKind::ErrorRatio),
        )
        .collect();
    let result = classify(&window(), &fresh, ends_at());
    assert_eq!(result.status, ObservationStatus::Healthy, "{result:?}");

    let stale: Vec<Sample> = [181, 191, 201, 211, 221, 231, 241, 251, 261, 271]
        .map(|s| sample(SampleKind::ErrorRatio, s, 0.0))
        .into_iter()
        .chain(
            complete_fresh_samples()
                .into_iter()
                .filter(|s| s.kind != SampleKind::ErrorRatio),
        )
        .collect();
    let result = classify(&window(), &stale, ends_at());
    assert_unknown(&result, UnknownReason::StaleSignals);
}

#[test]
fn minimum_samples_per_kind() {
    // Generation needs 3 distinct observation times, restarts 3, error ratio 10.
    let mut two_generation = complete_fresh_samples();
    two_generation.retain(|s| s.kind != SampleKind::Generation);
    two_generation.extend([30, 60].map(|s| sample(SampleKind::Generation, s, 7.0)));
    let result = classify(&window(), &two_generation, ends_at());
    assert_unknown(&result, UnknownReason::InsufficientSamples);

    let mut two_restarts = complete_fresh_samples();
    two_restarts.retain(|s| s.kind != SampleKind::Restarts);
    two_restarts.extend([60, 120].map(|s| sample(SampleKind::Restarts, s, 0.0)));
    let result = classify(&window(), &two_restarts, ends_at());
    assert_unknown(&result, UnknownReason::InsufficientSamples);

    // Three restart series at one observation time are one distinct time.
    let mut one_restart_time = complete_fresh_samples();
    one_restart_time.retain(|s| s.kind != SampleKind::Restarts);
    one_restart_time.extend([60, 60, 60].map(|s| sample(SampleKind::Restarts, s, 0.0)));
    let result = classify(&window(), &one_restart_time, ends_at());
    assert_unknown(&result, UnknownReason::InsufficientSamples);

    let mut nine_ratios = complete_fresh_samples();
    nine_ratios.retain(|s| s.kind != SampleKind::ErrorRatio);
    nine_ratios.extend((1..=9).map(|k| sample(SampleKind::ErrorRatio, k * 10, 0.0)));
    let result = classify(&window(), &nine_ratios, ends_at());
    assert_unknown(&result, UnknownReason::InsufficientSamples);
}

#[test]
fn complete_fresh_window_is_healthy() {
    let result = classify(&window(), &complete_fresh_samples(), ends_at());
    assert_eq!(result.status, ObservationStatus::Healthy, "{result:?}");
    assert_eq!(result.reason, None);
    assert!(result.signals.is_empty(), "{result:?}");
    assert!(result.status.passes());
}

#[test]
fn generation_change_is_unknown() {
    // A generation sample other than the window's generation wins over the open window.
    let mut samples = complete_fresh_samples();
    samples.push(sample(SampleKind::Generation, 5, (GENERATION - 1) as f64));
    let result = classify(&window(), &samples, at(1));
    assert_unknown(&result, UnknownReason::GenerationChanged);
}

#[test]
fn empty_window_is_unknown_no_samples() {
    let result = classify(&window(), &[], ends_at());
    assert_unknown(&result, UnknownReason::NoSamples);

    let failed = Window {
        source_failed: true,
        ..window()
    };
    let result = classify(&failed, &[], ends_at());
    assert_unknown(&result, UnknownReason::SourceUnavailable);
}

#[test]
fn late_start_is_unknown_even_with_fresh_samples() {
    let late = Window {
        late_start: true,
        ..window()
    };
    let result = classify(&late, &complete_fresh_samples(), ends_at());
    assert_unknown(&result, UnknownReason::LateStart);
}

#[test]
fn only_healthy_passes() {
    let statuses = [
        ObservationStatus::Observing,
        ObservationStatus::Healthy,
        ObservationStatus::Finding,
        ObservationStatus::Unknown,
    ];
    for status in statuses {
        assert_eq!(
            status.passes(),
            status == ObservationStatus::Healthy,
            "{status:?}"
        );
    }
}

#[test]
fn status_strings_are_exact() {
    let statuses = [
        (ObservationStatus::Observing, "observing"),
        (ObservationStatus::Healthy, "healthy"),
        (ObservationStatus::Finding, "finding"),
        (ObservationStatus::Unknown, "unknown"),
    ];
    for (status, text) in statuses {
        assert_eq!(status.as_str(), text);
    }
    let reasons = [
        (UnknownReason::NoSamples, "no_samples"),
        (UnknownReason::StaleSignals, "stale_signals"),
        (UnknownReason::InsufficientSamples, "insufficient_samples"),
        (UnknownReason::GenerationChanged, "generation_changed"),
        (UnknownReason::SourceUnavailable, "source_unavailable"),
        (UnknownReason::LateStart, "late_start"),
    ];
    for (reason, text) in reasons {
        assert_eq!(reason.as_str(), text);
    }
    let kinds = [
        (SampleKind::Generation, "generation"),
        (SampleKind::Restarts, "restarts"),
        (SampleKind::ErrorRatio, "error_ratio"),
    ];
    for (kind, text) in kinds {
        assert_eq!(kind.as_str(), text);
    }
}

#[test]
fn restart_value_two_is_a_finding_before_end() {
    let mut samples = complete_fresh_samples();
    samples.retain(|s| s.kind != SampleKind::Restarts);
    samples.extend([60, 120, 180].map(|s| sample(SampleKind::Restarts, s, 0.0)));
    samples.push(sample(SampleKind::Restarts, 90, 2.0));
    let result = classify(&window(), &samples, at(1));
    assert_eq!(result.status, ObservationStatus::Finding, "{result:?}");
    assert_eq!(result.signals, vec![SampleKind::Restarts]);
}

#[test]
fn error_ratios_from_cumulative_counters() {
    let base = Utc.with_ymd_and_hms(2026, 12, 26, 12, 0, 0).unwrap();
    let point = |seconds: i64, pod: &str, total: f64, errors: f64| RequestPoint {
        observed_at: base + Duration::seconds(seconds),
        pod: pod.into(),
        total,
        errors,
    };
    let points = [
        point(0, "pod-a", 100.0, 0.0),
        point(60, "pod-a", 200.0, 10.0),
        point(0, "pod-b", 50.0, 0.0),
        point(60, "pod-b", 150.0, 5.0),
    ];
    // The first point of each pod is only the baseline; both deltas fall in the 12:01 bucket.
    let ratios = error_ratios(&points);
    assert_eq!(ratios, vec![(base + Duration::seconds(60), 15.0 / 200.0)]);
}

#[test]
fn negative_delta_counts_as_zero() {
    // A counter reset must not produce a negative ratio.
    let base = Utc.with_ymd_and_hms(2026, 12, 26, 12, 0, 0).unwrap();
    let points = [
        RequestPoint {
            observed_at: base,
            pod: "pod-a".into(),
            total: 500.0,
            errors: 50.0,
        },
        RequestPoint {
            observed_at: base + Duration::seconds(60),
            pod: "pod-a".into(),
            total: 10.0,
            errors: 1.0,
        },
    ];
    let ratios = error_ratios(&points);
    assert_eq!(ratios, vec![(base + Duration::seconds(60), 0.0)]);
}

#[test]
fn no_traffic_is_zero_ratio() {
    let base = Utc.with_ymd_and_hms(2026, 12, 26, 12, 0, 0).unwrap();
    let points = [
        RequestPoint {
            observed_at: base,
            pod: "pod-a".into(),
            total: 100.0,
            errors: 0.0,
        },
        RequestPoint {
            observed_at: base + Duration::seconds(60),
            pod: "pod-a".into(),
            total: 100.0,
            errors: 0.0,
        },
    ];
    let ratios = error_ratios(&points);
    assert_eq!(ratios, vec![(base + Duration::seconds(60), 0.0)]);
}

#[test]
fn single_and_double_spikes_are_not_findings() {
    // Two consecutive spikes and one restart of value 1 stay below the finding rule.
    let mut samples = complete_fresh_samples();
    samples.retain(|s| s.kind != SampleKind::ErrorRatio);
    let ratios = [0.0, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0];
    for (k, value) in ratios.iter().enumerate() {
        samples.push(sample(SampleKind::ErrorRatio, (k as i64 + 1) * 10, *value));
    }
    samples.retain(|s| s.kind != SampleKind::Restarts);
    samples.extend([60, 120, 180].map(|s| sample(SampleKind::Restarts, s, 0.0)));
    samples.push(sample(SampleKind::Restarts, 90, 1.0));
    samples.reverse();
    let result = classify(&window(), &samples, ends_at());
    assert_eq!(result.status, ObservationStatus::Healthy, "{result:?}");
}

#[test]
fn three_consecutive_spikes_are_a_finding() {
    // Samples arrive out of time order; the rule works on the time order.
    let mut samples = complete_fresh_samples();
    samples.retain(|s| s.kind != SampleKind::ErrorRatio);
    let ratios = [(50, 0.06), (40, 0.2), (30, 0.05), (20, 0.0), (10, 0.0)];
    for (seconds, value) in ratios {
        samples.push(sample(SampleKind::ErrorRatio, seconds, value));
    }
    samples.extend((6..=10).map(|k| sample(SampleKind::ErrorRatio, k * 10, 0.0)));
    samples.reverse();
    let result = classify(&window(), &samples, at(1));
    assert_eq!(result.status, ObservationStatus::Finding, "{result:?}");
    assert_eq!(result.signals, vec![SampleKind::ErrorRatio]);
}

#[test]
fn window_missing_a_kind_is_unknown() {
    // Healthy needs fresh, on-time samples of every kind; a missing kind never passes.
    for kind in [
        SampleKind::Generation,
        SampleKind::Restarts,
        SampleKind::ErrorRatio,
    ] {
        let samples: Vec<Sample> = complete_fresh_samples()
            .into_iter()
            .filter(|s| s.kind != kind)
            .collect();
        let result = classify(&window(), &samples, ends_at());
        assert_eq!(
            result.status,
            ObservationStatus::Unknown,
            "{kind:?}: {result:?}"
        );
        assert!(result.reason.is_some(), "{kind:?}: {result:?}");
        assert!(!result.status.passes(), "{kind:?}");
    }
}

#[test]
fn detected_finding_wins_over_missing_kind() {
    // Ingress samples are absent, but a restart counter of 2 is a confirmed finding.
    let mut samples: Vec<Sample> = complete_fresh_samples()
        .into_iter()
        .filter(|s| s.kind != SampleKind::ErrorRatio)
        .collect();
    samples.retain(|s| s.kind != SampleKind::Restarts);
    samples.extend([60, 120, 180].map(|s| sample(SampleKind::Restarts, s, 0.0)));
    samples.push(sample(SampleKind::Restarts, 90, 2.0));
    let result = classify(&window(), &samples, at(1));
    assert_eq!(result.status, ObservationStatus::Finding, "{result:?}");
    assert_eq!(result.signals, vec![SampleKind::Restarts]);
}

#[test]
fn errors_without_traffic_skip_the_bucket() {
    // The total counter reset (its delta clamps to 0) while the errors counter still grew:
    // there is no traffic to divide by, so the bucket is skipped, not reported as 0.0.
    let base = Utc.with_ymd_and_hms(2026, 12, 26, 12, 0, 0).unwrap();
    let points = [
        RequestPoint {
            observed_at: base,
            pod: "pod-a".into(),
            total: 500.0,
            errors: 50.0,
        },
        RequestPoint {
            observed_at: base + Duration::seconds(60),
            pod: "pod-a".into(),
            total: 10.0,
            errors: 60.0,
        },
    ];
    assert_eq!(error_ratios(&points), vec![]);
}
