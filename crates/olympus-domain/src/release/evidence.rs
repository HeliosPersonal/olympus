//! The shape of one result and the values that evidence and targets carry.

use chrono::DateTime;
use serde_json::{Map, Value};
use uuid::Uuid;

use super::{EvidenceKind, EvidenceStatus};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ResultError {
    #[error("the result is simulated or estimated")]
    Simulated,
    #[error("the result has an invalid shape")]
    Invalid,
}

fn is_lower_hex(text: &str, length: usize) -> bool {
    text.len() == length && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// 40 lower-case hex digits.
pub fn is_commit_sha(text: &str) -> bool {
    is_lower_hex(text, 40)
}

/// `sha256:` and 64 lower-case hex digits.
pub fn is_image_digest(text: &str) -> bool {
    text.strip_prefix("sha256:")
        .is_some_and(|hex| is_lower_hex(hex, 64))
}

/// `^[a-z0-9][a-z0-9-]{0,62}$`.
pub fn is_target_id(text: &str) -> bool {
    text.len() <= 63
        && !text.starts_with('-')
        && !text.is_empty()
        && text
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-'))
}

/// A named value of a release target: 1 to 200 characters.
pub fn is_target_value(text: &str) -> bool {
    (1..=200).contains(&text.chars().count())
}

fn is_marked(value: &Value) -> bool {
    match value {
        Value::Object(map) => map.iter().any(|(key, value)| {
            (matches!(key.as_str(), "simulated" | "estimated") && value == &Value::Bool(true))
                || is_marked(value)
        }),
        Value::Array(items) => items.iter().any(is_marked),
        _ => false,
    }
}

fn exactly<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a Map<String, Value>> {
    value
        .as_object()
        .filter(|map| map.len() == keys.len() && keys.iter().all(|key| map.contains_key(*key)))
}

fn text<'a>(map: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    map.get(key).and_then(Value::as_str)
}

fn count(map: &Map<String, Value>, key: &str) -> Option<u64> {
    map.get(key).and_then(Value::as_u64)
}

fn instant(map: &Map<String, Value>, key: &str) -> Option<()> {
    DateTime::parse_from_rfc3339(text(map, key)?).ok()?;
    Some(())
}

fn build(result: &Value, image_repo: &str) -> Option<bool> {
    let map = exactly(result, &["image"])?;
    (text(map, "image")? == image_repo).then_some(true)
}

fn tests(result: &Value) -> Option<bool> {
    let map = exactly(result, &["suite", "passed", "failed", "skipped"])?;
    (text(map, "suite")? == "dotnet-test").then_some(())?;
    count(map, "skipped")?;
    Some(count(map, "failed")? == 0 && count(map, "passed")? >= 1)
}

fn smoke(result: &Value, image_digest: &str) -> Option<bool> {
    let map = exactly(
        result,
        &[
            "status",
            "fixture_id",
            "image_digest_run",
            "health_status",
            "cleanup",
            "started_at",
            "finished_at",
        ],
    )?;
    let status = text(map, "status").filter(|v| ["passed", "failed", "timeout"].contains(v))?;
    let cleanup = text(map, "cleanup").filter(|v| ["removed", "failed"].contains(v))?;
    text(map, "fixture_id").filter(|v| !v.is_empty())?;
    let ran = text(map, "image_digest_run").filter(|v| is_image_digest(v))?;
    let health = count(map, "health_status")?;
    instant(map, "started_at")?;
    instant(map, "finished_at")?;
    Some(status == "passed" && cleanup == "removed" && health == 200 && ran == image_digest)
}

fn pair(result: &Value) -> Option<bool> {
    let map = exactly(
        result,
        &["implementation_commit_sha", "qa_commit_sha", "verdict_id"],
    )?;
    text(map, "implementation_commit_sha").filter(|v| is_commit_sha(v))?;
    text(map, "qa_commit_sha").filter(|v| is_commit_sha(v))?;
    Uuid::parse_str(text(map, "verdict_id")?).ok()?;
    Some(true)
}

/// Whether the result of `kind` passed for the candidate image. A simulated or estimated mark
/// anywhere in the result is refused before the shape is looked at.
pub fn result_status(
    kind: EvidenceKind,
    result: &Value,
    image_repo: &str,
    image_digest: &str,
) -> Result<EvidenceStatus, ResultError> {
    if is_marked(result) {
        return Err(ResultError::Simulated);
    }
    let passed = match kind {
        EvidenceKind::Build => build(result, image_repo),
        EvidenceKind::Tests => tests(result),
        EvidenceKind::Smoke => smoke(result, image_digest),
        EvidenceKind::Pair => pair(result),
    };
    match passed {
        Some(true) => Ok(EvidenceStatus::Passed),
        Some(false) => Ok(EvidenceStatus::Failed),
        None => Err(ResultError::Invalid),
    }
}
