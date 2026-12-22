//! The analyst's brief and the rules that accept it.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::context_pack::{MAX_DOCUMENT_BYTES, is_safe_path};

const MAX_CRITERIA: usize = 50;
const MAX_CASES: usize = 200;
const MAX_INTERFACES: usize = 100;
const CRITERION_CHARS: std::ops::RangeInclusive<usize> = 20..=2000;
const CASE_CHARS: std::ops::RangeInclusive<usize> = 1..=1000;
const REASON_CHARS: std::ops::RangeInclusive<usize> = 10..=500;
const FIRST_REASON: &str = "initial";
const PLACEHOLDERS: [&str; 5] = ["tbd", "todo", "???", "to be decided", "to be determined"];
const INTERFACE_KINDS: [&str; 5] = ["function", "type", "route", "cli", "file"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BriefDoc {
    pub schema_version: u16,
    pub task_id: Uuid,
    pub task_revision: i32,
    pub context_pack_id: Uuid,
    pub criteria: Vec<Criterion>,
    pub cases: Vec<BriefCase>,
    pub interfaces: Vec<DeclaredInterface>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Criterion {
    pub id: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BriefCase {
    pub id: String,
    pub criterion_ids: Vec<String>,
    pub description: String,
    pub expected: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeclaredInterface {
    pub path: String,
    pub symbol: String,
    pub kind: String,
    pub signature: String,
}

#[derive(Debug, Clone)]
pub struct BriefFacts {
    pub run_task_id: Uuid,
    pub run_task_revision: i32,
    /// The cited pack is a pack of this run at the run's source revision.
    pub context_pack_matches: bool,
    pub current_revision: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BriefError {
    #[error("unsupported schema version {0}")]
    UnsupportedSchema(u16),
    #[error("the brief has no acceptance criteria")]
    NoCriteria,
    #[error("criterion {id:?} has {len} characters")]
    CriterionLength { id: String, len: usize },
    #[error("criterion {id:?} holds the placeholder {token:?}")]
    Placeholder { id: String, token: String },
    #[error("{0:?} is not a well formed id")]
    InvalidId(String),
    #[error("id {0:?} is used twice")]
    DuplicateId(String),
    #[error("case {0:?} names no criterion")]
    CaseWithoutCriterion(String),
    #[error("the description or expected result of case {0:?} has a wrong length")]
    CaseLength(String),
    #[error("case {case:?} names the unknown criterion {criterion:?}")]
    UnknownCriterion { case: String, criterion: String },
    #[error("no case covers criterion {0:?}")]
    UncoveredCriterion(String),
    #[error("the brief has no cases")]
    NoCases,
    #[error("the brief declares no interfaces")]
    NoInterfaces,
    #[error("declared interface {0} is invalid")]
    InvalidInterface(usize),
    #[error("{0} is over the limit")]
    TooMany(&'static str),
    #[error("the brief is for another task")]
    TaskMismatch,
    #[error("the run is at task revision {current}")]
    StaleTaskRevision { current: i32 },
    #[error("the context pack is not this run's pack at its source revision")]
    ContextPackMismatch,
    #[error("the reason has {len} characters or is not allowed for this revision")]
    InvalidReason { len: usize },
    #[error("the current brief revision is {current}")]
    StaleRevision { current: i32 },
    #[error("the brief is superseded by revision {current_revision} ({current_id})")]
    Superseded {
        current_revision: i32,
        current_id: Uuid,
    },
    #[error("the brief is not part of this run")]
    NotFound,
}

fn chars(value: &str) -> usize {
    value.trim().chars().count()
}

/// Whether `id` is `prefix` followed by a number without a leading zero of at most `digits`.
fn is_numbered_id(id: &str, prefix: &str, digits: usize) -> bool {
    id.strip_prefix(prefix).is_some_and(|number| {
        number.len() <= digits
            && number.starts_with(|first: char| matches!(first, '1'..='9'))
            && number.bytes().all(|byte| byte.is_ascii_digit())
    })
}

fn check_count(
    len: usize,
    max: usize,
    empty: BriefError,
    name: &'static str,
) -> Option<BriefError> {
    match len {
        0 => Some(empty),
        len if len > max => Some(BriefError::TooMany(name)),
        _ => None,
    }
}

/// Checks the criteria and returns their ids.
fn check_criteria<'a>(doc: &'a BriefDoc, errors: &mut Vec<BriefError>) -> BTreeSet<&'a str> {
    errors.extend(check_count(
        doc.criteria.len(),
        MAX_CRITERIA,
        BriefError::NoCriteria,
        "criteria",
    ));
    let mut ids = BTreeSet::new();
    for Criterion { id, text } in &doc.criteria {
        if !is_numbered_id(id, "AC-", 3) {
            errors.push(BriefError::InvalidId(id.clone()));
        }
        if !ids.insert(id.as_str()) {
            errors.push(BriefError::DuplicateId(id.clone()));
        }
        let len = chars(text);
        if !CRITERION_CHARS.contains(&len) {
            errors.push(BriefError::CriterionLength {
                id: id.clone(),
                len,
            });
        }
        let lower = text.to_lowercase();
        if let Some(token) = PLACEHOLDERS.iter().find(|token| lower.contains(*token)) {
            errors.push(BriefError::Placeholder {
                id: id.clone(),
                token: (*token).to_owned(),
            });
        }
    }
    ids
}

fn check_cases(doc: &BriefDoc, criteria: &BTreeSet<&str>, errors: &mut Vec<BriefError>) {
    errors.extend(check_count(
        doc.cases.len(),
        MAX_CASES,
        BriefError::NoCases,
        "cases",
    ));
    let mut ids = BTreeSet::new();
    let mut covered = BTreeSet::new();
    for case in &doc.cases {
        if !is_numbered_id(&case.id, "C-", 4) {
            errors.push(BriefError::InvalidId(case.id.clone()));
        }
        if !ids.insert(case.id.as_str()) {
            errors.push(BriefError::DuplicateId(case.id.clone()));
        }
        if case.criterion_ids.is_empty() {
            errors.push(BriefError::CaseWithoutCriterion(case.id.clone()));
        }
        for criterion in &case.criterion_ids {
            if !criteria.contains(criterion.as_str()) {
                errors.push(BriefError::UnknownCriterion {
                    case: case.id.clone(),
                    criterion: criterion.clone(),
                });
            }
            covered.insert(criterion.as_str());
        }
        if [&case.description, &case.expected]
            .iter()
            .any(|text| !CASE_CHARS.contains(&chars(text)))
        {
            errors.push(BriefError::CaseLength(case.id.clone()));
        }
    }
    errors.extend(
        criteria
            .difference(&covered)
            .map(|id| BriefError::UncoveredCriterion((*id).to_owned())),
    );
}

fn check_interfaces(doc: &BriefDoc, errors: &mut Vec<BriefError>) {
    errors.extend(check_count(
        doc.interfaces.len(),
        MAX_INTERFACES,
        BriefError::NoInterfaces,
        "interfaces",
    ));
    for (index, interface) in doc.interfaces.iter().enumerate() {
        if !is_safe_path(&interface.path)
            || chars(&interface.symbol) == 0
            || chars(&interface.signature) == 0
            || !INTERFACE_KINDS.contains(&interface.kind.as_str())
        {
            errors.push(BriefError::InvalidInterface(index));
        }
    }
}

/// Every rule the brief and its submission break.
pub fn validate_brief(
    doc: &BriefDoc,
    reason: &str,
    expected_current_revision: Option<i32>,
    facts: &BriefFacts,
) -> Vec<BriefError> {
    let mut errors = Vec::new();
    if doc.schema_version != 1 {
        errors.push(BriefError::UnsupportedSchema(doc.schema_version));
    }
    if doc.task_id != facts.run_task_id {
        errors.push(BriefError::TaskMismatch);
    }
    if doc.task_revision != facts.run_task_revision {
        errors.push(BriefError::StaleTaskRevision {
            current: facts.run_task_revision,
        });
    }
    if !facts.context_pack_matches {
        errors.push(BriefError::ContextPackMismatch);
    }
    let criteria = check_criteria(doc, &mut errors);
    check_cases(doc, &criteria, &mut errors);
    check_interfaces(doc, &mut errors);
    if expected_current_revision != facts.current_revision {
        errors.push(BriefError::StaleRevision {
            current: facts.current_revision.unwrap_or(0),
        });
    }
    let len = chars(reason);
    // The database cannot store every control character.
    let printable = !reason
        .trim()
        .contains(|c: char| c.is_control() && !matches!(c, '\n' | '\t'));
    let allowed = match facts.current_revision {
        None => reason.trim() == FIRST_REASON,
        Some(_) => REASON_CHARS.contains(&len) && printable,
    };
    if !allowed {
        errors.push(BriefError::InvalidReason { len });
    }
    if serde_json::to_vec(doc).map_or(true, |bytes| bytes.len() > MAX_DOCUMENT_BYTES) {
        errors.push(BriefError::TooMany("document_bytes"));
    }
    errors
}
