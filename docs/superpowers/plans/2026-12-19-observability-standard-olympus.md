# Observability Standard — Olympus Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Publish the Olympus observability standard and implement it in the Rust workspace (OTLP traces and metrics, contract JSON logs with `trace_id`, HTTP server span and duration metric in `olympus-api`).

**Architecture:** `olympus-core::telemetry` becomes a module directory: `resource` (pure resource-attribute rules), `logfmt` (contract JSON event formatter), `init` (providers, subscriber, flush guard). `olympus-api` gets an axum middleware `observe` that creates the server span (continuing W3C `traceparent`) and records `http.server.request.duration` in seconds.

**Tech Stack:** Rust 2024, tracing 0.1, tracing-subscriber 0.3, opentelemetry / opentelemetry_sdk / opentelemetry-otlp / opentelemetry-http 0.33, tracing-opentelemetry 0.34, axum 0.8.

Spec: [2026-12-19-observability-standard-design.md](../specs/2026-12-19-observability-standard-design.md). Scope of this plan: spec delivery steps 1 and 2. The .NET layer with the Constant Learning migration (step 3, repository `constant-learning`) and the Helios doc update (step 4, repository `infrastructure-helios`) get their own plans.

**Repository rules (AGENTS.md):** no commit on `main`; Conventional Commits without scope and without AI trailers; never commit `.env`. This work is not a queue card: run it on two branches, `docs/observability-standard` (Task 1, one PR) and `feature/observability-rust-layer` (Tasks 2-8, one PR), both from `main`. Do not stage the untracked `.codex/`.

## Facts verified while planning (do not re-derive)

- OTLP over HTTP must use the feature `reqwest-blocking-client`. With `reqwest-client` the batch thread has no Tokio runtime and `shutdown()` fails with "channel is empty and sending half is closed". Verified against a local collector: `POST /v1/traces` and `POST /v1/metrics` arrive with the blocking client.
- `tracing::Span::current()` returns an empty span inside a subscriber callback when the subscriber was installed with `with_default`/`set_default`. It works with a global subscriber (`try_init`), which is what the binaries use. Therefore the formatter test that checks `trace_id` lives in its own test file and installs a global subscriber; one test per file.
- A bare `SdkTracerProvider::builder().build()` (no exporter) still produces valid trace and span ids.
- `InMemoryMetricExporter` needs the `opentelemetry_sdk` feature `testing`.
- Bins currently log to stderr and keep stdout for the `started` JSON line; `crates/olympus-api/tests/process.rs` depends on that. Do not move logs to stdout.
- Existing code logs errors as `error = %err`; the formatter maps the field `error` to `error.message`, so no call site changes.

## File structure

| Path | Responsibility |
|---|---|
| `docs/foundation/observability-standard.md` (create) | The contract, normative |
| `docs/architecture-decisions.md` (modify) | ARCH-38 row |
| `docs/foundation/README.md` (modify) | Link to the standard |
| `Cargo.toml` (modify) | Workspace dependency versions |
| `crates/olympus-core/Cargo.toml` (modify) | Core dependencies |
| `crates/olympus-core/src/telemetry.rs` → `telemetry/mod.rs` (move+modify) | Re-exports `init_tracing`, `TelemetryGuard` |
| `crates/olympus-core/src/telemetry/resource.rs` (create) | Resource attribute rules |
| `crates/olympus-core/src/telemetry/logfmt.rs` (create) | `ContractJson` event formatter |
| `crates/olympus-core/src/telemetry/init.rs` (create) | Providers, subscriber, guard |
| `crates/olympus-core/tests/telemetry_resource.rs` (create) | Resource tests |
| `crates/olympus-core/tests/telemetry_log_plain.rs` (create) | Log format without a span |
| `crates/olympus-core/tests/telemetry_log_span.rs` (create) | Log format with a span (global subscriber) |
| `crates/olympus-api/Cargo.toml` (modify) | Middleware dependencies |
| `crates/olympus-api/src/observe.rs` (create) | HTTP span and duration metric |
| `crates/olympus-api/src/lib.rs`, `src/app.rs` (modify) | Register module and layer |
| `crates/olympus-api/tests/http_observability.rs` (create) | Middleware test |
| `crates/olympus-api/src/main.rs`, `crates/olympus-orchestrator/src/main.rs` (modify) | Hold the guard |

---

## Part A — Standard document and decision (branch `docs/observability-standard`)

### Task 1: Standard document, ADR row, README link

**Files:**
- Create: `docs/foundation/observability-standard.md`
- Modify: `docs/architecture-decisions.md` (table row after ARCH-36, line ~55)
- Modify: `docs/foundation/README.md`
- Also commit: the spec and this plan from `docs/superpowers/`

- [ ] **Step 1: Branch from main with the planning documents**

The spec is committed on `docs/observability-standard-design` (commit `4c63eca`) plus an uncommitted edit; the plan is untracked. Reuse that branch:

```bash
cd /Users/vmelnichenko/personal/olympus
git switch docs/observability-standard-design
git switch -c docs/observability-standard
git add docs/superpowers/specs docs/superpowers/plans
git commit -m "docs: add the observability standard plan"
```

Expected: branch `docs/observability-standard` has two commits above `main`.

- [ ] **Step 2: Create `docs/foundation/observability-standard.md`**

Start with this exact header, then copy the spec sections `### Resource attributes`, `### Logs`, `### Traces`, `### Metrics` verbatim (promote each heading one level to `##`), then append the two tables below.

```markdown
# Observability standard

Normative for every Olympus solution: Olympus core, Constant Learning and later projects. Decision: [ARCH-38](../architecture-decisions.md). Transport and routing are owned by Helios: [Helios telemetry guide](../../../infrastructure-helios/docs/OBSERVABILITY.md). The contract follows OpenTelemetry semantic conventions; where this document is silent, the OpenTelemetry convention applies.

A solution complies when its services satisfy every rule below and pass the contract tests of their stack layer.
```

Append after the Metrics section:

```markdown
## Implementation layers

| Stack | Layer | Location |
|---|---|---|
| Rust | `olympus_core::telemetry::init_tracing(service)` and `olympus-api` `observe` middleware | `crates/olympus-core/src/telemetry/`, `crates/olympus-api/src/observe.rs` |
| .NET | ServiceDefaults-style project with one `Program.cs` call | planned in the Constant Learning repository |

## Environment variables

| Variable | Meaning |
|---|---|
| `OTEL_SERVICE_NAME` | Overrides `service.name` |
| `OTEL_RESOURCE_ATTRIBUTES` | `key=value` pairs, override defaults |
| `OTEL_EXPORTER_OTLP_ENDPOINT` | Enables OTLP export of traces and metrics; unset means no export |
| `OTEL_SDK_DISABLED` | `true` disables export |
| `RUST_LOG` | Rust log filter, default `info` |
| `OLYMPUS_LOG_FORMAT` | Rust: `json` (default) or `text` for local work |
```

- [ ] **Step 3: Add the ARCH-38 row**

Insert after the ARCH-36 row in the table of `docs/architecture-decisions.md`:

```markdown
| ARCH-38 | Every Olympus solution follows one [observability standard](foundation/observability-standard.md) based on OpenTelemetry semantic conventions, implemented once per stack in a shared layer. | Resource attributes `service.name`, `service.namespace`, `service.version`, `deployment.environment.name`; JSON logs with `trace_id` and `span_id`; span names `<domain>.<operation>`; metrics in seconds with bounded labels. Constant Learning renames its `*_ms` metrics to `*_seconds`. Helios routing is unchanged. |
```

- [ ] **Step 4: Link from `docs/foundation/README.md`**

Add one bullet to the existing list of foundation documents (match the surrounding format):

```markdown
- [Observability standard](observability-standard.md) — logs, traces and metrics contract for every solution.
```

- [ ] **Step 5: Check links and commit**

```bash
cd /Users/vmelnichenko/personal/olympus
grep -n "observability-standard" docs/architecture-decisions.md docs/foundation/README.md
ls docs/foundation/observability-standard.md
node tools/sdd/task-route.js next >/dev/null && echo route-ok
git add docs/foundation/observability-standard.md docs/architecture-decisions.md docs/foundation/README.md
git commit -m "docs: publish the observability standard"
```

Expected: both greps print a line, `route-ok` prints. Open the PR to `main` (the PR changes `architecture-decisions.md`, not a protected path; the owner reviews it because it records a decision).

---

## Part B — Rust layer (branch `feature/observability-rust-layer`, from `main`)

Part B does not depend on Part A's merge.

### Task 2: Dependencies and module directory

**Files:**
- Modify: `Cargo.toml` (`[workspace.dependencies]`)
- Modify: `crates/olympus-core/Cargo.toml`
- Move: `crates/olympus-core/src/telemetry.rs` → `crates/olympus-core/src/telemetry/mod.rs`

- [ ] **Step 1: Create the branch**

```bash
cd /Users/vmelnichenko/personal/olympus
git switch main && git switch -c feature/observability-rust-layer
```

- [ ] **Step 2: Add workspace dependencies**

Append to `[workspace.dependencies]` in `Cargo.toml`:

```toml
opentelemetry = "0.33"
opentelemetry_sdk = "0.33"
opentelemetry-otlp = { version = "0.33", default-features = false, features = ["trace", "metrics", "http-proto", "reqwest-blocking-client"] }
opentelemetry-http = "0.33"
tracing-opentelemetry = "0.34"
```

- [ ] **Step 3: Add core dependencies**

In `crates/olympus-core/Cargo.toml` under `[dependencies]`:

```toml
opentelemetry = { workspace = true }
opentelemetry_sdk = { workspace = true }
opentelemetry-otlp = { workspace = true }
tracing-opentelemetry = { workspace = true }
```

Under `[dev-dependencies]`:

```toml
opentelemetry = { workspace = true }
opentelemetry_sdk = { workspace = true }
tracing-opentelemetry = { workspace = true }
tracing-subscriber = { workspace = true }
```

- [ ] **Step 4: Turn `telemetry.rs` into a module directory**

```bash
mkdir crates/olympus-core/src/telemetry
git mv crates/olympus-core/src/telemetry.rs crates/olympus-core/src/telemetry/mod.rs
```

- [ ] **Step 5: Verify the workspace still builds and passes the license gate**

```bash
cargo build --workspace 2>&1 | tail -3
cargo deny check 2>&1 | tail -5
```

Expected: build finishes without errors. `cargo deny` prints `advisories ok, bans ok, licenses ok, sources ok`. If `cargo deny` is not installed, say so in the PR description. If a new transitive license is rejected, stop and ask the owner; do not edit `deny.toml`.

- [ ] **Step 6: Commit**

```bash
git add Cargo.toml Cargo.lock crates/olympus-core/Cargo.toml crates/olympus-core/src/telemetry
git commit -m "build: add OpenTelemetry dependencies"
```

### Task 3: Resource attributes (pure function)

**Files:**
- Create: `crates/olympus-core/src/telemetry/resource.rs`
- Modify: `crates/olympus-core/src/telemetry/mod.rs`
- Test: `crates/olympus-core/tests/telemetry_resource.rs`

- [ ] **Step 1: Write the failing test**

```rust
//! Resource attribute rules of the observability standard.

use std::collections::HashMap;

use olympus_core::telemetry::resource::resource_attributes;

fn attrs(env: &[(&str, &str)]) -> std::collections::BTreeMap<String, String> {
    let env: HashMap<String, String> = env.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
    resource_attributes("olympus-api", "1.2.3", &|key| env.get(key).cloned())
}

#[test]
fn defaults_follow_the_standard() {
    let a = attrs(&[]);
    assert_eq!(a["service.name"], "olympus-api");
    assert_eq!(a["service.namespace"], "olympus");
    assert_eq!(a["service.version"], "1.2.3");
    assert_eq!(a["deployment.environment.name"], "local");
}

#[test]
fn resource_attributes_env_overrides_defaults() {
    let a = attrs(&[(
        "OTEL_RESOURCE_ATTRIBUTES",
        "deployment.environment.name=production, service.namespace=constant-learning ,olympus.scope=platform",
    )]);
    assert_eq!(a["deployment.environment.name"], "production");
    assert_eq!(a["service.namespace"], "constant-learning");
    assert_eq!(a["olympus.scope"], "platform");
}

#[test]
fn service_name_env_wins_over_resource_attributes() {
    let a = attrs(&[
        ("OTEL_RESOURCE_ATTRIBUTES", "service.name=from-attrs"),
        ("OTEL_SERVICE_NAME", "from-env"),
    ]);
    assert_eq!(a["service.name"], "from-env");
}

#[test]
fn malformed_pairs_and_blank_service_name_are_ignored() {
    let a = attrs(&[("OTEL_RESOURCE_ATTRIBUTES", "novalue,=empty,k=v"), ("OTEL_SERVICE_NAME", "  ")]);
    assert_eq!(a["service.name"], "olympus-api");
    assert_eq!(a["k"], "v");
    assert!(!a.contains_key("novalue"));
}
```

- [ ] **Step 2: Run it to see it fail**

Run: `cargo test -p olympus-core --test telemetry_resource 2>&1 | tail -8`
Expected: compile error `unresolved import olympus_core::telemetry::resource`.

- [ ] **Step 3: Implement `resource.rs`**

```rust
//! Resource attributes shared by every signal (observability standard).

use std::collections::BTreeMap;

/// Default `service.namespace` for Olympus services.
pub const DEFAULT_NAMESPACE: &str = "olympus";

/// Builds the resource attributes. Precedence, lowest first: code defaults,
/// `OTEL_RESOURCE_ATTRIBUTES`, `OTEL_SERVICE_NAME` (for `service.name` only).
/// `deployment.environment.name` defaults to `local` when nothing sets it.
pub fn resource_attributes(
    service: &str,
    version: &str,
    lookup: &dyn Fn(&str) -> Option<String>,
) -> BTreeMap<String, String> {
    let mut attrs = BTreeMap::new();
    attrs.insert("service.name".to_owned(), service.to_owned());
    attrs.insert("service.namespace".to_owned(), DEFAULT_NAMESPACE.to_owned());
    attrs.insert("service.version".to_owned(), version.to_owned());
    if let Some(raw) = lookup("OTEL_RESOURCE_ATTRIBUTES") {
        for pair in raw.split(',') {
            if let Some((key, value)) = pair.split_once('=') {
                let (key, value) = (key.trim(), value.trim());
                if !key.is_empty() {
                    attrs.insert(key.to_owned(), value.to_owned());
                }
            }
        }
    }
    if let Some(name) = lookup("OTEL_SERVICE_NAME").filter(|name| !name.trim().is_empty()) {
        attrs.insert("service.name".to_owned(), name.trim().to_owned());
    }
    attrs
        .entry("deployment.environment.name".to_owned())
        .or_insert_with(|| "local".to_owned());
    attrs
}
```

- [ ] **Step 4: Register the module**

Add to the top of `crates/olympus-core/src/telemetry/mod.rs` (keep the existing content for now):

```rust
pub mod resource;
```

- [ ] **Step 5: Run the test**

Run: `cargo test -p olympus-core --test telemetry_resource 2>&1 | tail -8`
Expected: `test result: ok. 4 passed`.

- [ ] **Step 6: Commit**

```bash
git add crates/olympus-core
git commit -m "feat: derive telemetry resource attributes"
```

### Task 4: Contract JSON log formatter

**Files:**
- Create: `crates/olympus-core/src/telemetry/logfmt.rs`
- Modify: `crates/olympus-core/src/telemetry/mod.rs`
- Test: `crates/olympus-core/tests/telemetry_log_plain.rs`, `crates/olympus-core/tests/telemetry_log_span.rs`

- [ ] **Step 1: Write the failing plain-event test** (`tests/telemetry_log_plain.rs`)

```rust
//! Contract JSON log line without an active span.

use std::io;
use std::sync::{Arc, Mutex};

use olympus_core::telemetry::logfmt::ContractJson;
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
    assert!(line["timestamp"].as_str().expect("timestamp").ends_with('Z'));
    assert!(line.get("trace_id").is_none(), "no span, no trace id: {text}");
}
```

- [ ] **Step 2: Write the failing span test** (`tests/telemetry_log_span.rs`, one test only: it installs the global subscriber)

```rust
//! Contract JSON log line inside a span carries trace_id and span_id.
//! Keep exactly one test in this file: it installs the global subscriber, which is the
//! production setup (`Span::current()` is not visible to formatters under a scoped one).

use std::io;
use std::sync::{Arc, Mutex};

use olympus_core::telemetry::logfmt::ContractJson;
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
```

- [ ] **Step 3: Run them to see them fail**

Run: `cargo test -p olympus-core --test telemetry_log_plain --test telemetry_log_span 2>&1 | tail -8`
Expected: compile error `unresolved import olympus_core::telemetry::logfmt`.

- [ ] **Step 4: Implement `logfmt.rs`**

```rust
//! One JSON object per log line following the observability standard.
//!
//! Fields: `timestamp` (RFC 3339 UTC, milliseconds), `level` (lower case), `message`,
//! `service.name`, `trace_id` and `span_id` (only inside a valid span), plus the event
//! fields. An event field named `error` is written as `error.message`.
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

const RESERVED: [&str; 6] = ["timestamp", "level", "message", "service.name", "trace_id", "span_id"];

/// Event formatter producing the contract JSON line.
pub struct ContractJson {
    service: String,
}

impl ContractJson {
    pub fn new(service: impl Into<String>) -> Self {
        Self { service: service.into() }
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
        self.0.insert(field_name(field), Value::from(value.to_string()));
    }
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.0.insert(field_name(field), Value::from(format!("{value:?}")));
    }
}

impl<S, N> FormatEvent<S, N> for ContractJson
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(&self, _ctx: &FmtContext<'_, S, N>, mut writer: Writer<'_>, event: &Event<'_>) -> fmt::Result {
        let mut fields = Fields::default();
        event.record(&mut fields);
        let mut out = Map::new();
        out.insert(
            "timestamp".to_owned(),
            Value::from(Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)),
        );
        out.insert("level".to_owned(), Value::from(event.metadata().level().as_str().to_ascii_lowercase()));
        out.insert("message".to_owned(), fields.0.remove("message").unwrap_or_else(|| Value::from("")));
        out.insert("service.name".to_owned(), Value::from(self.service.clone()));
        let context = tracing::Span::current().context();
        let span_context = context.span().span_context().clone();
        if span_context.is_valid() {
            out.insert("trace_id".to_owned(), Value::from(span_context.trace_id().to_string()));
            out.insert("span_id".to_owned(), Value::from(span_context.span_id().to_string()));
        }
        for (key, value) in fields.0 {
            if !RESERVED.contains(&key.as_str()) {
                out.insert(key, value);
            }
        }
        let line = serde_json::to_string(&Value::Object(out)).map_err(|_| fmt::Error)?;
        writeln!(writer, "{line}")
    }
}
```

- [ ] **Step 5: Register the module**

Add to `crates/olympus-core/src/telemetry/mod.rs` next to `pub mod resource;`:

```rust
pub mod logfmt;
```

- [ ] **Step 6: Run the tests**

Run: `cargo test -p olympus-core --test telemetry_log_plain --test telemetry_log_span 2>&1 | grep -E "^test |test result"`
Expected: both tests `ok`.

- [ ] **Step 7: Commit**

```bash
git add crates/olympus-core
git commit -m "feat: write contract JSON logs with trace ids"
```

### Task 5: Initialisation, OTLP providers and flush guard

**Files:**
- Create: `crates/olympus-core/src/telemetry/init.rs`
- Modify: `crates/olympus-core/src/telemetry/mod.rs` (replace the old `init_tracing`)
- Test: `crates/olympus-core/tests/telemetry_init.rs`

- [ ] **Step 1: Write the failing test** (`tests/telemetry_init.rs`; one test, global subscriber)

```rust
//! `init_tracing` without an OTLP endpoint installs logging only and returns a guard.

use olympus_core::telemetry::{export_enabled, init_tracing};

#[test]
fn export_is_off_without_endpoint_or_when_disabled() {
    assert!(!export_enabled(&|_| None));
    assert!(!export_enabled(&|k| (k == "OTEL_EXPORTER_OTLP_ENDPOINT").then(|| "  ".to_owned())));
    assert!(export_enabled(&|k| (k == "OTEL_EXPORTER_OTLP_ENDPOINT").then(|| "http://alloy:4318".to_owned())));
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
```

- [ ] **Step 2: Run it to see it fail**

Run: `cargo test -p olympus-core --test telemetry_init 2>&1 | tail -6`
Expected: compile error, `export_enabled` unresolved.

- [ ] **Step 3: Implement `init.rs`**

```rust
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
    let endpoint = lookup("OTEL_EXPORTER_OTLP_ENDPOINT").is_some_and(|value| !value.trim().is_empty());
    endpoint && lookup("OTEL_SDK_DISABLED").as_deref() != Some("true")
}

/// Installs the global subscriber and, when `OTEL_EXPORTER_OTLP_ENDPOINT` is set, the OTLP
/// trace and metric exporters (HTTP, read from the standard `OTEL_EXPORTER_OTLP_*` variables).
/// Logs go to stderr because stdout carries only the `started` line. The filter comes from
/// `RUST_LOG` (default `info`); `OLYMPUS_LOG_FORMAT=text` selects plain text for local work.
/// Call it inside the Tokio runtime of `main` and keep the returned guard until exit.
pub fn init_tracing(service: &'static str) -> TelemetryGuard {
    let lookup = |key: &str| std::env::var(key).ok();
    let attrs = resource_attributes(service, VERSION, &lookup);
    let service_name = attrs.get("service.name").cloned().unwrap_or_else(|| service.to_owned());
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));

    let mut tracer = None;
    let mut meter = None;
    if export_enabled(&lookup) {
        let resource = Resource::builder_empty()
            .with_attributes(attrs.iter().map(|(key, value)| KeyValue::new(key.clone(), value.clone())))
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
        Ok("text") => tracing_subscriber::fmt::layer().with_writer(std::io::stderr).boxed(),
        _ => tracing_subscriber::fmt::layer()
            .event_format(ContractJson::new(service_name))
            .with_writer(std::io::stderr)
            .boxed(),
    };
    let otel_layer = tracer
        .as_ref()
        .map(|provider| tracing_opentelemetry::layer().with_tracer(provider.tracer(service)));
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
```

- [ ] **Step 4: Replace `mod.rs`**

`crates/olympus-core/src/telemetry/mod.rs` becomes exactly:

```rust
//! Telemetry setup following the [observability standard](../../../../docs/foundation/observability-standard.md).

mod init;
pub mod logfmt;
pub mod resource;

pub use init::{TelemetryGuard, export_enabled, init_tracing};
```

- [ ] **Step 5: Run the tests and clippy**

```bash
cargo test -p olympus-core --test telemetry_init 2>&1 | grep -E "^test |test result"
cargo clippy -p olympus-core --all-targets -- -D warnings 2>&1 | tail -5
```

Expected: 2 tests `ok`; clippy prints no warnings. If clippy reports a lint in the test files (for example `unwrap_used`), the tests above already use `expect`; fix any remaining one in the same way, do not add `allow`.

- [ ] **Step 6: Commit**

```bash
git add crates/olympus-core
git commit -m "feat: export traces and metrics over OTLP"
```

### Task 6: HTTP server span and duration metric in olympus-api

**Files:**
- Modify: `crates/olympus-api/Cargo.toml`
- Create: `crates/olympus-api/src/observe.rs`
- Modify: `crates/olympus-api/src/lib.rs`, `crates/olympus-api/src/app.rs`
- Test: `crates/olympus-api/tests/http_observability.rs` (one test: global subscriber and global meter provider)

- [ ] **Step 1: Add dependencies**

`crates/olympus-api/Cargo.toml` `[dependencies]`:

```toml
opentelemetry = { workspace = true }
opentelemetry-http = { workspace = true }
tracing-opentelemetry = { workspace = true }
```

`[dev-dependencies]`:

```toml
opentelemetry = { workspace = true }
opentelemetry_sdk = { workspace = true, features = ["testing"] }
tracing-opentelemetry = { workspace = true }
tracing-subscriber = { workspace = true }
```

- [ ] **Step 2: Write the failing test** (`tests/http_observability.rs`)

```rust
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
    tracing::Span::current().context().span().span_context().trace_id().to_string()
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
    let body = axum::body::to_bytes(response.into_body(), 1024).await.expect("body");
    assert_eq!(std::str::from_utf8(&body).expect("utf-8"), trace_id, "span must continue the caller trace");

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
                        let attrs: Vec<String> =
                            point.attributes().map(|kv| format!("{}={}", kv.key, kv.value)).collect();
                        for expected in [
                            "http.route=/ping",
                            "http.request.method=GET",
                            "http.response.status_code=200",
                        ] {
                            assert!(attrs.iter().any(|a| a == expected), "missing {expected} in {attrs:?}");
                        }
                        seen = true;
                    }
                }
            }
        }
    }
    assert!(seen, "the duration histogram must have a data point");
}
```

- [ ] **Step 3: Run it to see it fail**

Run: `cargo test -p olympus-api --test http_observability 2>&1 | tail -6`
Expected: compile error, `olympus_api::observe` unresolved.

- [ ] **Step 4: Implement `observe.rs`**

```rust
//! HTTP server observability: a server span that continues the caller's W3C trace and the
//! `http.server.request.duration` histogram in seconds (observability standard).

use std::sync::OnceLock;
use std::time::Instant;

use axum::extract::{MatchedPath, Request};
use axum::middleware::Next;
use axum::response::Response;
use opentelemetry::metrics::Histogram;
use opentelemetry::{KeyValue, global};
use opentelemetry_http::HeaderExtractor;
use tracing::Instrument;
use tracing_opentelemetry::OpenTelemetrySpanExt;

fn duration_histogram() -> &'static Histogram<f64> {
    static HISTOGRAM: OnceLock<Histogram<f64>> = OnceLock::new();
    HISTOGRAM.get_or_init(|| {
        global::meter("olympus-api")
            .f64_histogram("http.server.request.duration")
            .with_unit("s")
            .with_description("Duration of HTTP server requests.")
            .build()
    })
}

/// Axum middleware: wrap with `axum::middleware::from_fn(observe)`.
/// Labels are method, matched route template (`unmatched` when no route matched) and status
/// code, never the raw path.
pub async fn observe(request: Request, next: Next) -> Response {
    let method = request.method().as_str().to_owned();
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map_or_else(|| "unmatched".to_owned(), |path| path.as_str().to_owned());
    let span = tracing::info_span!(
        "http.server.request",
        otel.kind = "server",
        http.request.method = %method,
        http.route = %route,
        http.response.status_code = tracing::field::Empty,
        otel.status_code = tracing::field::Empty,
    );
    let parent = global::get_text_map_propagator(|p| p.extract(&HeaderExtractor(request.headers())));
    let _ = span.set_parent(parent);
    let started = Instant::now();
    let response = next.run(request).instrument(span.clone()).await;
    let status = response.status().as_u16();
    span.record("http.response.status_code", status);
    if status >= 500 {
        span.record("otel.status_code", "ERROR");
    }
    duration_histogram().record(
        started.elapsed().as_secs_f64(),
        &[
            KeyValue::new("http.request.method", method),
            KeyValue::new("http.route", route),
            KeyValue::new("http.response.status_code", i64::from(status)),
        ],
    );
    response
}
```

- [ ] **Step 5: Register the module and the layer**

`crates/olympus-api/src/lib.rs`: add `pub mod observe;` next to the other `pub mod` lines.

`crates/olympus-api/src/app.rs`, replace `build_router`:

```rust
/// Builds the HTTP router. Paths outside the registered routes answer 404 with an empty body.
/// Every request passes through [`crate::observe::observe`].
pub fn build_router(state: AppState) -> Router {
    routes::router()
        .with_state(state)
        .layer(axum::middleware::from_fn(crate::observe::observe))
}
```

- [ ] **Step 6: Run the new test and the existing API tests**

```bash
cargo test -p olympus-api --test http_observability 2>&1 | grep -E "^test |test result"
cargo test -p olympus-api 2>&1 | grep -E "test result|FAILED|skipped|ignored"
```

Expected: `http_observability` ok. The other API tests behave as on `main`; compare with `git stash`-free baseline by running `git switch main && cargo test -p olympus-api` first if any differs. Tests that need PostgreSQL must run or be reported as skipped with the reason (AGENTS.md step 11).

- [ ] **Step 7: Commit**

```bash
git add crates/olympus-api
git commit -m "feat: trace and time HTTP requests"
```

### Task 7: Hold the guard in both binaries

**Files:**
- Modify: `crates/olympus-api/src/main.rs:20`
- Modify: `crates/olympus-orchestrator/src/main.rs:18`

- [ ] **Step 1: Edit both call sites**

In each file replace

```rust
    telemetry::init_tracing(SERVICE);
```

with

```rust
    let _telemetry = telemetry::init_tracing(SERVICE);
```

- [ ] **Step 2: Build and run the process tests**

```bash
cargo build --workspace 2>&1 | tail -3
cargo test -p olympus-api --test process 2>&1 | grep -E "^test |test result"
```

Expected: build clean; the process test still passes (stdout keeps only the `started` line).

- [ ] **Step 3: Commit**

```bash
git add crates/olympus-api/src/main.rs crates/olympus-orchestrator/src/main.rs
git commit -m "feat: flush telemetry on exit"
```

### Task 8: End-to-end check against a mock OTLP receiver, full verification, PR

**Files:** none changed unless a check fails.

- [ ] **Step 1: Run the orchestrator-free smoke check with a local collector**

Start a receiver that records POST paths (run in the background; stop only this process by its PID):

```bash
cat > /tmp/olympus-otlp-mock.py <<'EOF'
import http.server
class H(http.server.BaseHTTPRequestHandler):
    def do_POST(s):
        n = int(s.headers.get('content-length', 0)); s.rfile.read(n)
        print("POST", s.path, n, flush=True)
        s.send_response(200); s.send_header('content-length', '0'); s.end_headers()
    def log_message(*a): pass
http.server.HTTPServer(('127.0.0.1', 4318), H).serve_forever()
EOF
python3 /tmp/olympus-otlp-mock.py > /tmp/olympus-otlp-mock.log 2>&1 &
echo $! > /tmp/olympus-otlp-mock.pid
```

Run a service that exercises the guard (the API needs a database; if none is configured, use this one-off example instead, which uses the same `init_tracing` and flush path):

```bash
mkdir -p crates/olympus-core/examples
cat > crates/olympus-core/examples/telemetry_smoke.rs <<'EOF'
//! Manual smoke check: emits one span and one log line, then flushes.
#[tokio::main]
async fn main() {
    let _telemetry = olympus_core::telemetry::init_tracing("olympus-smoke");
    let span = tracing::info_span!("smoke.run");
    let _entered = span.enter();
    tracing::info!("smoke event");
}
EOF
OTEL_EXPORTER_OTLP_ENDPOINT=http://127.0.0.1:4318 OTEL_RESOURCE_ATTRIBUTES=deployment.environment.name=smoke \
  cargo run -q -p olympus-core --example telemetry_smoke 2>&1 | tail -3
cat /tmp/olympus-otlp-mock.log
kill "$(cat /tmp/olympus-otlp-mock.pid)"
```

Expected: stderr shows two JSON lines (`tracing initialised`, `smoke event`), the second with `trace_id` and `span_id` and `"service.name":"olympus-smoke"`; the mock log shows `POST /v1/traces` and `POST /v1/metrics` (metrics appear on flush only when an instrument recorded data; if only `/v1/traces` appears, state that in the PR). Delete the example file afterwards (`git restore`-free: it is untracked, remove it with `rm crates/olympus-core/examples/telemetry_smoke.rs` and `rmdir crates/olympus-core/examples`); do not commit it.

- [ ] **Step 2: Run the full gates**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace 2>&1 | grep -E "test result|FAILED|ignored"
cargo deny check 2>&1 | tail -3
```

Expected: all pass. Report the PostgreSQL-dependent tests as run or skipped with the reason. If `cargo test --workspace` fails on a test unrelated to telemetry, run it on `main` to prove it is pre-existing and report that.

- [ ] **Step 3: Open the pull request**

```bash
git push -u origin feature/observability-rust-layer
gh pr create --base main --title "feat: add the Rust observability layer" --body "$(cat <<'EOF'
Implements steps 2 of the observability standard (docs/superpowers/specs/2026-12-19-observability-standard-design.md).

- olympus-core::telemetry: resource attributes, contract JSON logs with trace_id and span_id, OTLP traces and metrics over HTTP, flush guard
- olympus-api: observe middleware (server span continuing traceparent, http.server.request.duration in seconds)
- Logs stay on stderr; stdout keeps the started line

Verification: <paste the outputs of Task 8 steps 1 and 2, including skipped tests and why>
EOF
)"
```

Then follow the repository rule: owner-gated review; do not merge yourself (the change touches Rust code, not only fixtures or metadata).

---

## Self-review against the spec

| Spec requirement | Task |
|---|---|
| Resource attributes with env overrides | 3 |
| JSON logs, required fields, `error.message`, stderr for Rust | 4, 5 |
| `trace_id`/`span_id` correlation | 4 (test uses global subscriber, see Facts) |
| W3C propagation, span `http.server.request` | 5 (propagator), 6 |
| Metrics in seconds, bounded labels, HTTP RED duration | 6 (duration; error and rate derive from the same histogram's status label and count) |
| Runtime metrics for Rust | not in this plan: the OpenTelemetry Rust SDK has no standard runtime instrumentation; deferred, noted in the PR |
| Standard document and ARCH decision | 1 |
| Contract tests, mock OTLP smoke check | 3, 4, 6, 8 |
| .NET layer, Constant Learning migration, Helios doc | separate plans |

Known limits: `init_tracing` reads `OTEL_EXPORTER_OTLP_ENDPOINT` through the SDK's own variable handling (HTTP exporters append `/v1/traces` and `/v1/metrics`); the orchestrator has no HTTP server, so it gets logs and traces from `tracing` spans only; adding spans to workflow code (for example `workflow.claim_step`) is left to the cards that own that code.
