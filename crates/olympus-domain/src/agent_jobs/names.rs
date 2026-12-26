//! Names, the operation key and the time limits of an attempt's Job.

use chrono::{DateTime, Duration, Utc};

use crate::ids::{AttemptId, RunId};

/// Time around the agent's own wall limit: start, clone, upload.
const DEADLINE_MARGIN_SECONDS: i64 = 600;
const TOKEN_MARGIN_SECONDS: i64 = 120;

pub fn job_name(attempt: AttemptId) -> String {
    format!("olympus-agent-{}", attempt.as_uuid().simple())
}

pub fn attempt_secret_name(attempt: AttemptId) -> String {
    format!("olympus-attempt-{}", attempt.as_uuid().simple())
}

/// `<run>:<node_key>:<iteration>:<attempt_no>`.
pub fn operation_key(run: RunId, node_key: &str, iteration: i32, attempt_no: i32) -> String {
    format!("{run}:{node_key}:{iteration}:{attempt_no}")
}

pub fn active_deadline_seconds(max_wall_ms: u64) -> i64 {
    let wall = i64::try_from(max_wall_ms.div_ceil(1_000)).unwrap_or(i64::MAX);
    wall.saturating_add(DEADLINE_MARGIN_SECONDS)
}

/// When the token of a Job created `now` ends: after the Job itself.
pub fn token_expiry(now: DateTime<Utc>, active_deadline_seconds: i64) -> DateTime<Utc> {
    now + Duration::seconds(active_deadline_seconds) + Duration::seconds(TOKEN_MARGIN_SECONDS)
}

/// A DNS label: `^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$`.
pub fn is_namespace(name: &str) -> bool {
    (1..=63).contains(&name.len())
        && name
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-'))
        && !name.starts_with('-')
        && !name.ends_with('-')
}

/// `<name>@sha256:<64 lower-case hex digits>`, at most 200 characters.
pub fn is_pinned_image(image: &str) -> bool {
    let Some((name, digest)) = image.split_once("@sha256:") else {
        return false;
    };
    image.len() <= 200
        && !name.is_empty()
        && name
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'/' | b':' | b'-'))
        && digest.len() == 64
        && digest
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}
