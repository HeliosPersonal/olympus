//! Global telemetry setup: subscriber, OTLP providers, W3C propagator, flush guard.

use opentelemetry::KeyValue;
use opentelemetry::global;
use opentelemetry::trace::TracerProvider as _;
use opentelemetry_otlp::{MetricExporter, SpanExporter};
use opentelemetry_sdk::Resource;
use opentelemetry_sdk::metrics::SdkMeterProvider;
use opentelemetry_sdk::propagation::TraceContextPropagator;
use opentelemetry_sdk::trace::SdkTracerProvider;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer};

use super::logfmt::ContractJson;
use super::resource::resource_attributes;
use crate::VERSION;

/// Flushes and stops the OTLP exporters when dropped. Keep it alive until the process exits.
#[must_use = "dropping the guard flushes and stops telemetry; keep it until the process exits"]
pub struct TelemetryGuard {
    tracer: Option<SdkTracerProvider>,
    meter: Option<SdkMeterProvider>,
}

impl Drop for TelemetryGuard {
    fn drop(&mut self) {
        if let Some(tracer) = self.tracer.take() {
            let _ = tracer.shutdown();
        }
        if let Some(meter) = self.meter.take() {
            let _ = meter.shutdown();
        }
    }
}

/// True when OTLP export is configured: an endpoint is set and the SDK is not disabled.
pub fn export_enabled(lookup: &dyn Fn(&str) -> Option<String>) -> bool {
    let endpoint =
        lookup("OTEL_EXPORTER_OTLP_ENDPOINT").is_some_and(|value| !value.trim().is_empty());
    endpoint && lookup("OTEL_SDK_DISABLED").as_deref() != Some("true")
}

/// Installs the global subscriber and, when `OTEL_EXPORTER_OTLP_ENDPOINT` is set, the OTLP
/// trace and metric exporters (HTTP, read from the standard `OTEL_EXPORTER_OTLP_*` variables).
/// Logs go to stderr because stdout carries only the `started` line. The filter comes from
/// `RUST_LOG` (default `info`); `OLYMPUS_LOG_FORMAT=text` selects plain text for local work.
/// Call it inside the Tokio runtime of `main` and keep the returned guard until exit.
// reason: the sanctioned environment boundary
#[allow(clippy::disallowed_methods)]
pub fn init_tracing(service: &'static str) -> TelemetryGuard {
    let lookup = |key: &str| std::env::var(key).ok();
    let attrs = resource_attributes(service, VERSION, &lookup);
    let service_name = attrs
        .get("service.name")
        .cloned()
        .unwrap_or_else(|| service.to_owned());
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        EnvFilter::new(
            crate::runtime_settings::default_value(
                crate::runtime_settings::Binary::Orchestrator,
                "RUST_LOG",
            )
            .expect("catalogued log default"),
        )
    });

    let mut tracer = None;
    let mut meter = None;
    if export_enabled(&lookup) {
        let resource = Resource::builder_empty()
            .with_attributes(
                attrs
                    .iter()
                    .map(|(key, value)| KeyValue::new(key.clone(), value.clone())),
            )
            .build();
        if let Ok(exporter) = SpanExporter::builder().with_http().build() {
            tracer = Some(
                SdkTracerProvider::builder()
                    .with_batch_exporter(exporter)
                    .with_resource(resource.clone())
                    .build(),
            );
        }
        if let Ok(exporter) = MetricExporter::builder().with_http().build() {
            let provider = SdkMeterProvider::builder()
                .with_periodic_exporter(exporter)
                .with_resource(resource)
                .build();
            global::set_meter_provider(provider.clone());
            meter = Some(provider);
        }
    }
    global::set_text_map_propagator(TraceContextPropagator::new());

    let fmt_layer = match std::env::var("OLYMPUS_LOG_FORMAT").as_deref() {
        Ok("text") => tracing_subscriber::fmt::layer()
            .with_writer(std::io::stderr)
            .boxed(),
        _ => tracing_subscriber::fmt::layer()
            .event_format(ContractJson::new(service_name))
            .with_writer(std::io::stderr)
            .boxed(),
    };
    // Without export a provider with no exporter still assigns trace and span ids, so logs
    // carry them locally too.
    let id_provider = tracer
        .clone()
        .unwrap_or_else(|| SdkTracerProvider::builder().build());
    let otel_layer = tracing_opentelemetry::layer().with_tracer(id_provider.tracer(service));
    let installed = tracing_subscriber::registry()
        .with(fmt_layer)
        .with(otel_layer)
        .with(filter)
        .try_init();
    if installed.is_ok() {
        tracing::info!(service, version = VERSION, "tracing initialised");
    }
    TelemetryGuard { tracer, meter }
}
