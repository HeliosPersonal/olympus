use chrono::{DateTime, Utc};
pub use olympus_domain::clock::{Clock, SharedClock};
/// Reads the wall clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    // reason: sanctioned boundary until T18
    #[allow(clippy::disallowed_methods)]
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}
