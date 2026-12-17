//! Test harness shared by the crates that need a disposable PostgreSQL or a controllable clock.
//!
//! Enabled by the `testing` cargo feature. Production dependencies never enable it.

use std::sync::{Mutex, MutexGuard, PoisonError};

use chrono::{DateTime, Duration, Utc};

use crate::clock::Clock;

/// Environment variable that points integration tests at a disposable PostgreSQL.
pub const DATABASE_URL_ENV: &str = "OLYMPUS_TEST_DATABASE_URL";

const LOCAL_HOSTS: [&str; 5] = ["127.0.0.1", "localhost", "[::1]", "::1", "postgres"];

#[derive(thiserror::Error, Debug, PartialEq)]
pub enum HarnessError {
    #[error(
        "OLYMPUS_TEST_DATABASE_URL is not set. Integration tests need a disposable PostgreSQL: run 'docker compose up -d postgres' and export OLYMPUS_TEST_DATABASE_URL=postgres://postgres:postgres@127.0.0.1:55432/postgres."
    )]
    Missing,
    #[error(
        "OLYMPUS_TEST_DATABASE_URL is not set. Integration tests need a disposable PostgreSQL: run 'docker compose up -d postgres' and export OLYMPUS_TEST_DATABASE_URL=postgres://postgres:postgres@127.0.0.1:55432/postgres."
    )]
    Empty,
    #[error(
        "OLYMPUS_TEST_DATABASE_URL must point to a disposable local PostgreSQL (host 127.0.0.1, localhost or postgres); refusing '{host}'"
    )]
    NonLocal { host: String },
    #[error("OLYMPUS_TEST_DATABASE_URL is not a valid PostgreSQL URL: {0}")]
    Unparsable(String),
}

/// Validates the raw value of `OLYMPUS_TEST_DATABASE_URL` and returns it unchanged.
///
/// Pure, so it can be unit-tested without touching the environment. Refuses any host that is
/// not local, so a test never creates roles or databases on a shared server.
pub fn database_url_from(value: Option<&str>) -> Result<String, HarnessError> {
    let url = match value {
        None => return Err(HarnessError::Missing),
        Some(raw) if raw.trim().is_empty() => return Err(HarnessError::Empty),
        Some(raw) => raw,
    };
    let parsed = url::Url::parse(url).map_err(|e| HarnessError::Unparsable(e.to_string()))?;
    if !matches!(parsed.scheme(), "postgres" | "postgresql") {
        return Err(HarnessError::Unparsable(format!(
            "unsupported scheme '{}'",
            parsed.scheme()
        )));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| HarnessError::Unparsable("the URL has no host".to_owned()))?;
    if !LOCAL_HOSTS.contains(&host) {
        return Err(HarnessError::NonLocal {
            host: host.to_owned(),
        });
    }
    Ok(url.to_owned())
}

/// Reads `OLYMPUS_TEST_DATABASE_URL` and panics with an actionable message when it is unset,
/// empty, unparsable or non-local. Integration tests call this and never skip.
pub fn require_database_url() -> String {
    let value = std::env::var(DATABASE_URL_ENV).ok();
    match database_url_from(value.as_deref()) {
        Ok(url) => url,
        Err(err) => panic!("{err}"),
    }
}

/// A clock that only moves when the test tells it to.
#[derive(Debug)]
pub struct ManualClock {
    now: Mutex<DateTime<Utc>>,
}

impl ManualClock {
    pub fn new(start: DateTime<Utc>) -> Self {
        Self {
            now: Mutex::new(start),
        }
    }

    /// Replaces the current time.
    pub fn set(&self, at: DateTime<Utc>) {
        *self.locked() = at;
    }

    /// Moves the current time forward by `by`.
    pub fn advance(&self, by: Duration) {
        *self.locked() += by;
    }

    fn locked(&self) -> MutexGuard<'_, DateTime<Utc>> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Clock for ManualClock {
    fn now(&self) -> DateTime<Utc> {
        *self.locked()
    }
}
