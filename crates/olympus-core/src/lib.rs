pub mod clock;
pub mod config;
pub mod error;
pub mod shutdown;
pub mod telemetry;
#[cfg(feature = "testing")]
pub mod testing;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
