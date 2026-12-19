//! The `observe` middleware continues the incoming trace and records the duration in seconds.
//! Keep one test in this file: it installs global OpenTelemetry state.

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::get;
use olympus_api::observe::observe;
use opentelemetry::global;
use opentelemetry::trace::{TraceContextExt, TracerProvider as _};
use opentelemetry_sdk::metrics::data::{AggregatedMetrics, MetricData};
use opentelemetry_sdk::metrics::{InMemoryMetricExporter, PeriodicReader, SdkMeterProvider};
use opentelemetry_sdk::propagation::TraceContextPropagator;
use opentelemetry_sdk::trace::SdkTracerProvider;
use tower::ServiceExt;
use tracing_opentelemetry::OpenTelemetrySpanExt;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

async fn ping() -> String {
    tracing::Span::current()
        .context()
        .span()
        .span_context()
        .trace_id()
        .to_string()
}

#[tokio::test]
async fn continues_the_trace_and_records_duration_seconds() {
    let exporter = InMemoryMetricExporter::default();
    let meters = SdkMeterProvider::builder()
        .with_reader(PeriodicReader::builder(exporter.clone()).build())
        .build();
    global::set_meter_provider(meters.clone());
    global::set_text_map_propagator(TraceContextPropagator::new());
    let tracer = SdkTracerProvider::builder().build();
    tracing_subscriber::registry()
        .with(tracing_opentelemetry::layer().with_tracer(tracer.tracer("test")))
        .try_init()
        .expect("global subscriber");

    let app = Router::new()
        .route("/ping", get(ping))
        .layer(axum::middleware::from_fn(observe));
    let trace_id = "0af7651916cd43dd8448eb211c80319c";
    let request = Request::builder()
        .uri("/ping")
        .header("traceparent", format!("00-{trace_id}-b7ad6b7169203331-01"))
        .body(Body::empty())
        .expect("request");
    let response = app.oneshot(request).await.expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), 1024)
        .await
        .expect("body");
    assert_eq!(
        std::str::from_utf8(&body).expect("utf-8"),
        trace_id,
        "span must continue the caller trace"
    );

    meters.force_flush().expect("flush");
    let mut seen = false;
    for resource_metrics in exporter.get_finished_metrics().expect("metrics") {
        for scope in resource_metrics.scope_metrics() {
            for metric in scope.metrics() {
                if metric.name() != "http.server.request.duration" {
                    continue;
                }
                assert_eq!(metric.unit(), "s");
                if let AggregatedMetrics::F64(MetricData::Histogram(histogram)) = metric.data() {
                    for point in histogram.data_points() {
                        let attrs: Vec<String> = point
                            .attributes()
                            .map(|kv| format!("{}={}", kv.key, kv.value))
                            .collect();
                        for expected in [
                            "http.route=/ping",
                            "http.request.method=GET",
                            "http.response.status_code=200",
                        ] {
                            assert!(
                                attrs.iter().any(|a| a == expected),
                                "missing {expected} in {attrs:?}"
                            );
                        }
                        seen = true;
                    }
                }
            }
        }
    }
    assert!(seen, "the duration histogram must have a data point");
}
