//! Process plumbing: telemetry, shutdown, settings from the environment and the system clock.

pub mod clock;
pub mod config;
pub mod runtime_settings;
pub mod shutdown;
pub mod telemetry;
pub mod volumes;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
