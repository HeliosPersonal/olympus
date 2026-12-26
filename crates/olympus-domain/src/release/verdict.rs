//! Whether a candidate qualifies, and the revision of the evidence that says so.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{EVIDENCE_MAX_AGE_SECS, EvidenceKind, EvidenceStatus};

/// One stored evidence row, in `seq` order.
#[derive(Debug, Clone)]
pub struct EvidenceRow {
    pub kind: EvidenceKind,
    pub status: EvidenceStatus,
    pub producer_run_id: String,
    pub producer_run_attempt: i32,
    pub observed_at: DateTime<Utc>,
    pub result: Value,
}

#[derive(Debug, Clone)]
pub struct CandidateFacts {
    pub superseded: bool,
    /// The base digest of the target when the candidate was created.
    pub target_revision: Option<String>,
    /// The base digest of the target now.
    pub base_digest: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    MissingBuild,
    MissingTests,
    MissingSmoke,
    MissingPair,
    TestsFailed,
    SmokeFailed,
    ProducerRunMismatch,
    StaleEvidence,
    TargetChanged,
    Superseded,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Verdict {
    pub qualified: bool,
    pub reasons: Vec<Reason>,
}

/// The newest row of each kind, in the order of [`EvidenceKind::ALL`].
fn newest(rows: &[EvidenceRow]) -> [Option<&EvidenceRow>; 4] {
    EvidenceKind::ALL.map(|kind| rows.iter().rev().find(|row| row.kind == kind))
}

/// Judges the newest row of each kind. `rows` are in `seq` order.
pub fn evaluate(facts: &CandidateFacts, rows: &[EvidenceRow], now: DateTime<Utc>) -> Verdict {
    let counted = newest(rows);
    let [build, tests, smoke, pair] = counted;
    let failed =
        |row: Option<&EvidenceRow>| row.is_some_and(|r| r.status == EvidenceStatus::Failed);
    let other_run = |row: Option<&EvidenceRow>| matches!((build, row), (Some(b), Some(r)) if b.producer_run_id != r.producer_run_id);
    let oldest = now - Duration::seconds(EVIDENCE_MAX_AGE_SECS);
    let reasons: Vec<Reason> = [
        (build.is_none(), Reason::MissingBuild),
        (tests.is_none(), Reason::MissingTests),
        (smoke.is_none(), Reason::MissingSmoke),
        (pair.is_none(), Reason::MissingPair),
        (failed(tests), Reason::TestsFailed),
        (failed(smoke), Reason::SmokeFailed),
        (
            other_run(tests) || other_run(smoke),
            Reason::ProducerRunMismatch,
        ),
        (
            counted.iter().flatten().any(|r| r.observed_at < oldest),
            Reason::StaleEvidence,
        ),
        (
            facts.base_digest != facts.target_revision,
            Reason::TargetChanged,
        ),
        (facts.superseded, Reason::Superseded),
    ]
    .into_iter()
    .filter_map(|(holds, reason)| holds.then_some(reason))
    .collect();
    Verdict {
        qualified: reasons.is_empty(),
        reasons,
    }
}

/// Compact JSON with the object keys sorted at every level.
fn canonical(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<_> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            out.push('{');
            for (index, (key, value)) in entries.into_iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&Value::from(key.as_str()).to_string());
                out.push(':');
                canonical(value, out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                canonical(item, out);
            }
            out.push(']');
        }
        scalar => out.push_str(&scalar.to_string()),
    }
}

/// The SHA-256 of the newest row of each kind. `None` unless all four kinds are present.
pub fn verification_revision(rows: &[EvidenceRow]) -> Option<String> {
    let counted: Vec<Value> = newest(rows)
        .into_iter()
        .map(|row| {
            row.map(|r| {
                json!([
                    r.kind.as_str(),
                    r.producer_run_id,
                    r.producer_run_attempt,
                    r.status.as_str(),
                    r.result
                ])
            })
        })
        .collect::<Option<_>>()?;
    let mut text = String::new();
    canonical(&Value::Array(counted), &mut text);
    Some(
        Sha256::digest(text.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    )
}
