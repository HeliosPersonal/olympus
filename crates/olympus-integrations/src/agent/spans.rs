//! Turns span reports into `tracing` spans, which the telemetry layer exports.

use std::collections::BTreeMap;

use olympus_app::agent::ports::{AttemptSpan, SpanSink, SpanValue, TurnSpan};
use tracing::field::Empty;

pub struct TracingSpanSink;

/// A span takes a fixed set of fields, so every attribute either kind can have is declared.
fn emit(name: &str, attributes: &BTreeMap<&'static str, SpanValue>) {
    let span = tracing::info_span!(
        "agent",
        otel.name = name,
        gen_ai.operation.name = Empty,
        gen_ai.system = Empty,
        gen_ai.request.model = Empty,
        gen_ai.response.model = Empty,
        gen_ai.usage.input_tokens = Empty,
        gen_ai.usage.output_tokens = Empty,
        olympus.attempt_id = Empty,
        olympus.run_id = Empty,
        olympus.role = Empty,
        olympus.turn.index = Empty,
        olympus.client_version = Empty,
        olympus.profile_revision = Empty,
        olympus.outcome = Empty,
    );
    for (key, value) in attributes {
        match value {
            SpanValue::Str(text) => span.record(*key, text.as_str()),
            SpanValue::Int(number) => span.record(*key, *number),
        };
    }
}

impl SpanSink for TracingSpanSink {
    fn turn(&self, span: TurnSpan) {
        emit(&span.name, &span.attributes);
    }

    fn attempt(&self, span: AttemptSpan) {
        emit(&span.name, &span.attributes);
    }
}
