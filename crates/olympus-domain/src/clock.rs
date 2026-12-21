use chrono::{DateTime, Utc};
use std::sync::Arc;
pub trait Clock: Send + Sync {
    fn now(&self) -> DateTime<Utc>;
}
pub type SharedClock = Arc<dyn Clock>;
