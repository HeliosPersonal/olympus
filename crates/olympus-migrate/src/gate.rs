//! The verified-backup gate: migrations run only after a recent backup whose restore was checked.

use std::path::Path;

use chrono::{DateTime, Duration, Utc};
use olympus_platform::clock::Clock;
use serde::Deserialize;

const MAX_AGE_HOURS: i64 = 24;
/// Allowed clock skew between the backup host and this one.
const MAX_FUTURE_MINUTES: i64 = 5;

/// The fields of `LATEST.json` that the gate reads.
#[derive(Deserialize)]
struct Latest {
    set_id: String,
    created_at: DateTime<Utc>,
    verified_at: Option<DateTime<Utc>>,
    db_dump: DbDump,
}

#[derive(Deserialize)]
struct DbDump {
    sha256: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum GateFailure {
    #[error("no readable backup set with a dump checksum")]
    Missing,
    #[error("the latest backup is not verified")]
    Unverified,
    #[error("the latest backup is older than 24 hours or dated in the future")]
    Stale,
}

impl GateFailure {
    pub fn reason(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Unverified => "unverified",
            Self::Stale => "stale",
        }
    }
}

pub struct VerifiedBackup {
    pub set_id: String,
    pub age_hours: f64,
}

pub fn check(root: &Path, clock: &dyn Clock) -> Result<VerifiedBackup, GateFailure> {
    let text =
        std::fs::read_to_string(root.join("LATEST.json")).map_err(|_| GateFailure::Missing)?;
    let latest: Latest = serde_json::from_str(&text).map_err(|_| GateFailure::Missing)?;
    if latest.db_dump.sha256.is_none_or(|sum| sum.is_empty()) {
        return Err(GateFailure::Missing);
    }
    if latest.verified_at.is_none() {
        return Err(GateFailure::Unverified);
    }
    let age = clock.now() - latest.created_at;
    if age > Duration::hours(MAX_AGE_HOURS) || age < -Duration::minutes(MAX_FUTURE_MINUTES) {
        return Err(GateFailure::Stale);
    }
    Ok(VerifiedBackup {
        set_id: latest.set_id,
        age_hours: age.num_seconds() as f64 / 3600.0,
    })
}
