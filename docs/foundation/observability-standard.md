# Observability standard

Normative for every Olympus solution: Olympus core, Constant Learning and later projects. Decision: [ARCH-38](../architecture-decisions.md). Transport and routing are owned by Helios: [Helios telemetry guide](../../../infrastructure-helios/docs/OBSERVABILITY.md). The contract follows OpenTelemetry semantic conventions; where this document is silent, the OpenTelemetry convention applies.

A solution complies when its services satisfy every rule below and pass the contract tests of their stack layer.

## Resource attributes (all signals, all stacks)

| Attribute | Rule |
|---|---|
| `service.name` | `<solution>-<component>`, lower-case kebab: `olympus-api`, `olympus-orchestrator`. A solution with a single deployable uses the solution name alone (`constant-learning`), so the name stays stable if a second component is added later under a new, explicit name |
| `service.namespace` | `olympus` or `constant-learning` (the solution) |
| `service.version` | Build version or git SHA |
| `deployment.environment.name` | `staging`, `production`, `local` |
| `olympus.scope` | Optional; set through `OTEL_RESOURCE_ATTRIBUTES`, as the Helios label contract allows |

Set from `OTEL_SERVICE_NAME` and `OTEL_RESOURCE_ATTRIBUTES`; code supplies defaults only when the environment does not.

## Logs

- JSON, one object per line, on the container log (stdout or stderr; Alloy tails both). The Rust services write logs to stderr because their stdout carries only the `started` line. Local development may use a text format through an environment switch.
- Required fields: `timestamp` (RFC 3339 UTC), `level`, `message`, `service.name`, `trace_id` and `span_id` (when inside a span), `error.type` and `error.message` (on errors).
- Levels: `trace`, `debug`, `info`, `warn`, `error`; the same lower-case names in Rust and .NET.
- No secrets, tokens, personal data or full payloads. Identifiers are opaque ids.
- Logs inside a span carry its `trace_id` so logs and traces join in OpenObserve.

## Traces

- Propagation: W3C `traceparent` on every inter-service call.
- Span name: `<domain>.<operation>` in lower snake case, for example `workflow.claim_step`, `answer.evaluate`. No ids or user input in names.
- Custom attributes use the `olympus.*` namespace (for example `olympus.run_id`).
- Failure: set span status error and `error.type`.
- Agent spans follow ARCH-22 (GenAI attributes); transcripts are artifacts, not span payloads.
- HTTP server and client spans come from standard instrumentation, not hand-written.

## Metrics

- OTel instrument names, dot-separated, with units in metadata: `trainer.answer.duration` with unit `s` (Prometheus form `trainer_answer_duration_seconds`). OpenObserve stores OTLP series without the unit suffix (`trainer_answer_duration_bucket`, `_count`, `_sum`); the unit is in the metric metadata, so write queries against the names without `_seconds`.
- Durations are in **seconds**. Millisecond names (`*_ms`) are not allowed.
- Counters carry no `total` in the OTel name; the Prometheus exporter adds `_total`.
- Label cardinality is bounded: `outcome`, `operation`, `status_code`; never user, run or request ids.
- Every service exports at least HTTP server RED metrics (rate, errors, duration) and runtime metrics from standard instrumentation.
- Help text is English.

## Implementation layers

| Stack | Layer | Location |
|---|---|---|
| Rust | `olympus_platform::telemetry::init_tracing(service)` and `olympus-api` `observe` middleware | `crates/olympus-platform/src/telemetry/`, `crates/olympus-api/src/observe.rs` |
| .NET | ServiceDefaults-style project with one `Program.cs` call | planned in the Constant Learning repository |

## Environment variables

| Variable | Meaning |
|---|---|
| `OTEL_SERVICE_NAME` | Overrides `service.name` |
| `OTEL_RESOURCE_ATTRIBUTES` | `key=value` pairs, override defaults |
| `OTEL_EXPORTER_OTLP_ENDPOINT` | Enables OTLP export of traces and metrics; unset means no export |
| `OTEL_SDK_DISABLED` | `true` disables export |
| `RUST_LOG` | Rust log filter, default `info`; it applies to spans too, so `warn` also drops info-level spans and the trace ids of their logs |
| `OLYMPUS_LOG_FORMAT` | Rust: `json` (default) or `text` for local work |
