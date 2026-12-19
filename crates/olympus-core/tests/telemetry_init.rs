//! `init_tracing` without an OTLP endpoint installs logging only and returns a guard.

use olympus_core::telemetry::{export_enabled, init_tracing};

#[test]
fn export_is_off_without_endpoint_or_when_disabled() {
    assert!(!export_enabled(&|_| None));
    assert!(!export_enabled(
        &|k| (k == "OTEL_EXPORTER_OTLP_ENDPOINT").then(|| "  ".to_owned())
    ));
    assert!(export_enabled(
        &|k| (k == "OTEL_EXPORTER_OTLP_ENDPOINT").then(|| "http://alloy:4318".to_owned())
    ));
    assert!(!export_enabled(&|k| match k {
        "OTEL_EXPORTER_OTLP_ENDPOINT" => Some("http://alloy:4318".to_owned()),
        "OTEL_SDK_DISABLED" => Some("true".to_owned()),
        _ => None,
    }));
}

#[test]
fn init_without_endpoint_returns_a_guard() {
    // The test environment sets no OTEL_EXPORTER_OTLP_ENDPOINT.
    let _guard = init_tracing("olympus-test");
    tracing::info!("telemetry initialised in test");
}
