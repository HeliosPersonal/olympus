//! Telemetry setup following the [observability standard](../../../../docs/foundation/observability-standard.md).

mod init;
pub mod logfmt;
pub mod ops_metrics;
pub mod resource;

pub use init::{TelemetryGuard, export_enabled, init_tracing};
