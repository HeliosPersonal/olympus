//! One JSON object per log line following the observability standard.
//!
//! Fields: `timestamp` (RFC 3339 UTC, milliseconds), `level` (lower case), `message`,
//! `service.name`, `trace_id` and `span_id` (only inside a valid span), plus the event
//! fields (a field named like a reserved key is written as `fields.<name>`). An event field named `error` is written as `error.message`.
//! `trace_id` needs the global subscriber (`Span::current()` is empty inside formatter
//! callbacks of a scoped subscriber); the binaries install the global one.

use std::fmt;

use chrono::{SecondsFormat, Utc};
use opentelemetry::trace::TraceContextExt;
use serde_json::{Map, Value};
use tracing::field::{Field, Visit};
use tracing::{Event, Subscriber};
use tracing_opentelemetry::OpenTelemetrySpanExt;
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields};
use tracing_subscriber::registry::LookupSpan;

const RESERVED: [&str; 6] = [
    "timestamp",
    "level",
    "message",
    "service.name",
    "trace_id",
    "span_id",
];

/// Event formatter producing the contract JSON line.
pub struct ContractJson {
    service: String,
}

impl ContractJson {
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }
}

#[derive(Default)]
struct Fields(Map<String, Value>);

fn field_name(field: &Field) -> String {
    if field.name() == "error" {
        "error.message".to_owned()
    } else {
        field.name().to_owned()
    }
}

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field_name(field), Value::from(value));
    }
    fn record_i64(&mut self, field: &Field, value: i64) {
        self.0.insert(field_name(field), Value::from(value));
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        self.0.insert(field_name(field), Value::from(value));
    }
    fn record_bool(&mut self, field: &Field, value: bool) {
        self.0.insert(field_name(field), Value::from(value));
    }
    fn record_f64(&mut self, field: &Field, value: f64) {
        self.0.insert(field_name(field), Value::from(value));
    }
    fn record_error(&mut self, field: &Field, value: &(dyn std::error::Error + 'static)) {
        self.0
            .insert(field_name(field), Value::from(value.to_string()));
    }
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.0
            .insert(field_name(field), Value::from(format!("{value:?}")));
    }
}

impl<S, N> FormatEvent<S, N> for ContractJson
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    // reason: the sanctioned wall clock boundary
    #[allow(clippy::disallowed_methods)]
    fn format_event(
        &self,
        _ctx: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        let mut fields = Fields::default();
        event.record(&mut fields);
        let mut out = Map::new();
        out.insert(
            "timestamp".to_owned(),
            Value::from(Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)),
        );
        out.insert(
            "level".to_owned(),
            Value::from(event.metadata().level().as_str().to_ascii_lowercase()),
        );
        out.insert(
            "message".to_owned(),
            fields
                .0
                .remove("message")
                .unwrap_or_else(|| Value::from("")),
        );
        out.insert("service.name".to_owned(), Value::from(self.service.clone()));
        let context = tracing::Span::current().context();
        let span_context = context.span().span_context().clone();
        if span_context.is_valid() {
            out.insert(
                "trace_id".to_owned(),
                Value::from(span_context.trace_id().to_string()),
            );
            out.insert(
                "span_id".to_owned(),
                Value::from(span_context.span_id().to_string()),
            );
        }
        for (key, value) in fields.0 {
            if RESERVED.contains(&key.as_str()) {
                out.insert(format!("fields.{key}"), value);
            } else {
                out.insert(key, value);
            }
        }
        let line = serde_json::to_string(&Value::Object(out)).map_err(|_| fmt::Error)?;
        writeln!(writer, "{line}")
    }
}
