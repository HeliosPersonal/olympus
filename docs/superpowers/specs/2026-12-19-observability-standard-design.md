# Olympus Observability Standard — design

Status: approved by the owner on 2026-12-19 (design); this spec awaits owner review.

## Goal

Every Olympus solution (Olympus core, Constant Learning, and any later project) emits logs, traces and metrics with the same names, attributes and formats, so one OpenObserve query works across all of them. A new project gets this by adding one shared layer, not by copying conventions.

## Current state (verified 2026-12-19)

| Project | Logs | Metrics | Traces |
|---|---|---|---|
| Helios (Alloy → OpenObserve) | Tails pod logs (stdout and stderr); apps only set `OTEL_EXPORTER_OTLP_ENDPOINT`, `OTEL_SERVICE_NAME`, `OTEL_RESOURCE_ATTRIBUTES` | Scrape plus OTLP push | OTLP push |
| Olympus (Rust) | `tracing_subscriber` JSON on stderr (`crates/olympus-core/src/telemetry.rs`); no resource attributes, no `trace_id` | none | no OTLP export; ARCH-22 plans GenAI spans |
| Constant Learning (.NET) | `AddSimpleConsole` text | Hand-written Prometheus exporter `TrainerMetrics`, `trainer_*_ms` | none |
| Overflow (.NET, reference) | pino JSON (webapp) | OTel via `Overflow.ServiceDefaults` | OTel via `Overflow.ServiceDefaults` |

Decision 6(a) in the decision record already routes Constant Learning OTLP signals to OpenObserve; the application does not export them yet.

## Decision

Adopt OpenTelemetry semantic conventions as the contract. Publish it as `docs/foundation/observability-standard.md` plus an ADR, and implement it in one shared layer per stack. Delivery transport stays as Helios defines it (OTLP to Alloy, container logs tailed by Alloy).

## The contract

### Resource attributes (all signals, all stacks)

| Attribute | Rule |
|---|---|
| `service.name` | `<solution>-<component>`, lower-case kebab: `olympus-api`, `olympus-orchestrator`, `constant-learning-api` |
| `service.namespace` | `olympus` or `constant-learning` (the solution) |
| `service.version` | Build version or git SHA |
| `deployment.environment.name` | `staging`, `production`, `local` |
| `olympus.scope` | Optional; set through `OTEL_RESOURCE_ATTRIBUTES`, as the Helios label contract allows |

Set from `OTEL_SERVICE_NAME` and `OTEL_RESOURCE_ATTRIBUTES`; code supplies defaults only when the environment does not.

### Logs

- JSON, one object per line, on the container log (stdout or stderr; Alloy tails both). The Rust services write logs to stderr because their stdout carries only the `started` line. Local development may use a text format through an environment switch.
- Required fields: `timestamp` (RFC 3339 UTC), `level`, `message`, `service.name`, `trace_id` and `span_id` (when inside a span), `error.type` and `error.message` (on errors).
- Levels: `trace`, `debug`, `info`, `warn`, `error`; the same lower-case names in Rust and .NET.
- No secrets, tokens, personal data or full payloads. Identifiers are opaque ids.
- Logs inside a span carry its `trace_id` so logs and traces join in OpenObserve.

### Traces

- Propagation: W3C `traceparent` on every inter-service call.
- Span name: `<domain>.<operation>` in lower snake case, for example `workflow.claim_step`, `answer.evaluate`. No ids or user input in names.
- Custom attributes use the `olympus.*` namespace (for example `olympus.run_id`).
- Failure: set span status error and `error.type`.
- Agent spans follow ARCH-22 (GenAI attributes); transcripts are artifacts, not span payloads.
- HTTP server and client spans come from standard instrumentation, not hand-written.

### Metrics

- OTel instrument names, dot-separated, with units in metadata: `trainer.answer.duration` with unit `s` (Prometheus form `trainer_answer_duration_seconds`).
- Durations are in **seconds**. Millisecond names (`*_ms`) are not allowed.
- Counters carry no `total` in the OTel name; the Prometheus exporter adds `_total`.
- Label cardinality is bounded: `outcome`, `operation`, `status_code`; never user, run or request ids.
- Every service exports at least HTTP server RED metrics (rate, errors, duration) and runtime metrics from standard instrumentation.
- Help text is English.

## Shared layers

- **Rust:** extend `olympus-core::telemetry` with `tracing-opentelemetry` and an OTLP exporter, add resource attributes, put `trace_id` and `span_id` in the JSON log, keep logs on stderr, keep `OLYMPUS_LOG_FORMAT` and `RUST_LOG`. Entry point stays `init_tracing(service)`; its signature may gain the component name.
- **.NET:** a `ServiceDefaults`-style project (modelled on `Overflow.ServiceDefaults/OpenTelemetryExtensions.cs`): JSON console logs, `AddOpenTelemetry` with `UseOtlpExporter()` for all three signals, ASP.NET Core, HttpClient and Runtime instrumentation, resource attributes. One extension call from `Program.cs`.
- A new solution adds the layer for its stack and the contract applies unchanged.

## Constant Learning migration

- Replace `AddSimpleConsole` with the JSON console from the shared layer.
- Replace `TrainerMetrics` and `MapLocalMetrics` with `System.Diagnostics.Metrics` instruments exported through OTel. All existing metrics move to seconds:

| Old | New (Prometheus form) |
|---|---|
| `trainer_today_ready_ms` | `trainer_today_ready_seconds` |
| `trainer_language_switch_ms` | `trainer_language_switch_seconds` |
| `trainer_answer_duration_ms` | `trainer_answer_duration_seconds` |
| `trainer_dictionary_search_duration_ms` | `trainer_dictionary_search_duration_seconds` |
| `trainer_progress_reset_total` (`outcome`) | unchanged name and label |
| `trainer_progress_reset_duration_ms` | `trainer_progress_reset_duration_seconds` |
| `trainer_extra_word_start_ms` | `trainer_extra_word_start_seconds` |
| `trainer_extra_practice_start_ms` | `trainer_extra_practice_start_seconds` |
| `trainer_stats_query_ms` | `trainer_stats_query_seconds` |

- The language-switch NFR (≤1500 ms) becomes ≤1.5 s in docs, tests and alerts. The client timing endpoint keeps receiving milliseconds from the browser and converts at the boundary.
- Existing tests (`TrainerMetricsTests`, `ProgressResetMetricsTests`, `ClientTimingControllerTests`) are updated with the renames. Dashboards and alerts in OpenObserve that use the old names are updated in the same change (not verified whether any exist; check before the rename).

## Verification

- Contract tests per stack: a log line has the required fields; resource attributes are present; a span log carries `trace_id`; metric names match `*_seconds` and carry no banned labels.
- A smoke check against a mock OTLP receiver (Helios has `mock_otlp.py`) confirms all three signals arrive with the resource attributes.
- Staging check in OpenObserve: one query by `service.namespace` returns logs, traces and metrics of both solutions.

## Delivery order (separate pull requests)

1. This standard document and ADR.
2. Rust layer in Olympus.
3. .NET layer and Constant Learning migration.
4. Update `infrastructure-helios/docs/OBSERVABILITY.md` to link the standard and its label contract.

## Out of scope

- Dashboards and alert rules beyond renaming affected metric names.
- Backend or Alloy changes; Helios routing stays as is.
- Overflow migration (it already follows OTel; align names in a later pass).
- Sampling policy and retention (separate decision if volume requires it).
