use std::time::Instant;

use chrono::{DateTime, Utc};
pub use olympus_domain::clock::{Clock, SharedClock};
/// Reads the wall clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    // reason: the sanctioned wall clock boundary
    #[allow(clippy::disallowed_methods)]
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

/// Reads the monotonic clock, for elapsed-time measurements.
// reason: the sanctioned monotonic clock boundary
#[allow(clippy::disallowed_methods)]
pub fn monotonic_now() -> Instant {
    Instant::now()
}
