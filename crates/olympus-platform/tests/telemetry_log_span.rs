//! Contract JSON log line inside a span carries trace_id and span_id.
//! Keep exactly one test in this file: it installs the global subscriber, which is the
//! production setup (`Span::current()` is not visible to formatters under a scoped one).

use std::io;
use std::sync::{Arc, Mutex};

use olympus_platform::telemetry::logfmt::ContractJson;
use opentelemetry::trace::TracerProvider as _;
use opentelemetry_sdk::trace::SdkTracerProvider;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

#[derive(Clone, Default)]
struct Buf(Arc<Mutex<Vec<u8>>>);

impl io::Write for Buf {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("buffer lock").extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Buf {
    type Writer = Buf;
    fn make_writer(&'a self) -> Buf {
        self.clone()
    }
}

#[test]
fn event_inside_a_span_has_trace_and_span_ids() {
    let buf = Buf::default();
    let provider = SdkTracerProvider::builder().build();
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::fmt::layer()
                .event_format(ContractJson::new("olympus-api"))
                .with_writer(buf.clone()),
        )
        .with(tracing_opentelemetry::layer().with_tracer(provider.tracer("test")))
        .try_init()
        .expect("global subscriber");
    {
        let _span = tracing::info_span!("workflow.claim_step").entered();
        tracing::info!("claimed");
    }
    let text = String::from_utf8(buf.0.lock().expect("buffer lock").clone()).expect("utf-8");
    let line: serde_json::Value = serde_json::from_str(text.trim()).expect("valid JSON");
    let trace_id = line["trace_id"].as_str().expect("trace_id");
    let span_id = line["span_id"].as_str().expect("span_id");
    assert_eq!(trace_id.len(), 32);
    assert_eq!(span_id.len(), 16);
    assert_ne!(trace_id, "00000000000000000000000000000000");
}
