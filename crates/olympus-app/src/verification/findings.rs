//! The findings that a blocked verification leaves.

use olympus_domain::{evidence::clean_text, workflow::roles::Role};
use serde_json::json;

use super::{VerifyError, ports::NewFinding};

const MAX_ENTRIES: usize = 100;
const MAX_ENTRY_BYTES: usize = 500;

fn list<'a>(entries: impl Iterator<Item = &'a str>) -> Vec<String> {
    entries
        .take(MAX_ENTRIES)
        .map(|entry| clean_text(entry, MAX_ENTRY_BYTES))
        .collect()
}

fn unverifiable(role: Role, reason: &'static str) -> NewFinding {
    NewFinding {
        kind: "unverifiable_head",
        detail: json!({"role": role.as_str(), "reason": reason}),
    }
}

/// `None` for a failure that says nothing about the work of a role.
pub(super) fn finding(failure: &VerifyError) -> Option<NewFinding> {
    let (kind, detail) = match failure {
        VerifyError::MissingContribution(role) => (
            "missing_contribution",
            json!({"role": role.as_str(), "responsible": role.as_str()}),
        ),
        VerifyError::ScopeViolation(role, violations) => {
            let violations: Vec<String> = violations.iter().map(ToString::to_string).collect();
            (
                "scope_violation",
                json!({
                    "role": role.as_str(),
                    "responsible": role.as_str(),
                    "violations": list(violations.iter().map(String::as_str)),
                }),
            )
        }
        VerifyError::MergeConflict(paths) => (
            "merge_conflict",
            json!({"paths": list(paths.iter().map(String::as_str))}),
        ),
        VerifyError::QaTampering(paths) => (
            "qa_tampering",
            json!({
                "paths": list(paths.iter().map(String::as_str)),
                "responsible": Role::Developer.as_str(),
            }),
        ),
        VerifyError::StaleCriteria { current_revision } => (
            "stale_criteria",
            json!({"current_revision": current_revision}),
        ),
        VerifyError::BaseMismatch(role) => return Some(unverifiable(*role, "base_mismatch")),
        VerifyError::UnknownCommit(role) => return Some(unverifiable(*role, "unknown_commit")),
        VerifyError::NotDescendant(role) => return Some(unverifiable(*role, "not_descendant")),
        VerifyError::TooLarge(role) => return Some(unverifiable(*role, "too_large")),
        _ => return None,
    };
    Some(NewFinding { kind, detail })
}
