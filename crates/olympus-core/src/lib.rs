pub mod clock;
pub mod config;
pub mod error;
pub mod shutdown;
pub mod telemetry;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
