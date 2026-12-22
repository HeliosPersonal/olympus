//! Contract JSON log line without an active span.

use std::io;
use std::sync::{Arc, Mutex};

use olympus_platform::telemetry::logfmt::ContractJson;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt;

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
fn event_has_the_contract_fields() {
    let buf = Buf::default();
    let subscriber = tracing_subscriber::registry().with(
        tracing_subscriber::fmt::layer()
            .event_format(ContractJson::new("olympus-api"))
            .with_writer(buf.clone()),
    );
    tracing::subscriber::with_default(subscriber, || {
        tracing::warn!(error = "boom", count = 3, "step failed");
    });
    let text = String::from_utf8(buf.0.lock().expect("buffer lock").clone()).expect("utf-8");
    assert_eq!(text.lines().count(), 1, "one JSON object per line: {text}");
    let line: serde_json::Value = serde_json::from_str(text.trim()).expect("valid JSON");
    assert_eq!(line["level"], "warn");
    assert_eq!(line["message"], "step failed");
    assert_eq!(line["service.name"], "olympus-api");
    assert_eq!(line["error.message"], "boom");
    assert_eq!(line["count"], 3);
    assert!(
        line["timestamp"]
            .as_str()
            .expect("timestamp")
            .ends_with('Z')
    );
    assert!(
        line.get("trace_id").is_none(),
        "no span, no trace id: {text}"
    );
}

#[test]
fn event_fields_named_like_reserved_keys_are_kept_under_a_prefix() {
    let buf = Buf::default();
    let subscriber = tracing_subscriber::registry().with(
        tracing_subscriber::fmt::layer()
            .event_format(ContractJson::new("olympus-api"))
            .with_writer(buf.clone()),
    );
    tracing::subscriber::with_default(subscriber, || {
        tracing::info!(level = "custom", trace_id = "abc", "hello");
    });
    let text = String::from_utf8(buf.0.lock().expect("buffer lock").clone()).expect("utf-8");
    let line: serde_json::Value = serde_json::from_str(text.trim()).expect("valid JSON");
    assert_eq!(line["level"], "info");
    assert_eq!(line["fields.level"], "custom");
    assert_eq!(line["fields.trace_id"], "abc");
    assert!(line.get("trace_id").is_none());
}
