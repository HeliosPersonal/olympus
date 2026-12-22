//! `init_tracing` without an OTLP endpoint installs logging only and returns a guard.

use olympus_platform::{telemetry::export_enabled, telemetry::init_tracing};
use opentelemetry::trace::TraceContextExt;
use tracing_opentelemetry::OpenTelemetrySpanExt;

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
    // Without export the subscriber still assigns trace ids, so logs correlate locally.
    let span = tracing::info_span!("test.span");
    let _entered = span.enter();
    let context = tracing::Span::current().context();
    assert!(context.span().span_context().is_valid());
}
