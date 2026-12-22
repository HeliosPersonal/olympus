//! The explorer's context pack and the rules that accept it.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const MAX_FILES: usize = 100;
pub const MAX_CONVENTIONS: usize = 50;
pub const MAX_DOCUMENT_BYTES: usize = 262_144;
const MAX_SPAN_LINES: u32 = 2000;
const MAX_WHY_CHARS: usize = 300;
const MAX_COMMANDS: usize = 20;
const MAX_COMMAND_CHARS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextPackDoc {
    pub schema_version: u16,
    pub source_revision: String,
    pub files: Vec<PackFile>,
    pub conventions: Vec<PackConvention>,
    pub test_commands: Vec<String>,
    pub decisions: Vec<String>,
    pub prior_findings: Vec<Uuid>,
    pub similar_tasks: Vec<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackFile {
    pub path: String,
    pub start_line: u32,
    pub end_line: u32,
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackConvention {
    pub text: String,
    pub source_path: String,
    pub line: u32,
}

/// What the repository holds under a path at a revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathFact {
    Absent,
    NotAFile,
    File { lines: u32 },
}

#[derive(Debug, Clone)]
pub struct PackFacts {
    pub run_source_revision: String,
    pub commit_exists: bool,
    pub paths: BTreeMap<String, PathFact>,
    /// The referenced findings that exist in the project.
    pub findings: BTreeSet<Uuid>,
    /// The referenced tasks that exist in the project.
    pub tasks: BTreeSet<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PackError {
    #[error("unsupported schema version {0}")]
    UnsupportedSchema(u16),
    #[error("path {0:?} does not exist at the source revision")]
    MissingPath(String),
    #[error("path {0:?} is not a regular file")]
    NotARegularFile(String),
    #[error("path {0:?} is not a safe relative path")]
    UnsafePath(String),
    #[error("range {start}..={end} of {path:?} is invalid")]
    InvalidRange { path: String, start: u32, end: u32 },
    #[error("line {end} is past the end of {path:?} with {line_count} lines")]
    RangeOutsideFile {
        path: String,
        end: u32,
        line_count: u32,
    },
    #[error("pack source revision {doc:?} differs from the run's {run:?}")]
    SourceRevisionMismatch { doc: String, run: String },
    #[error("the source revision is not a commit of the repository")]
    UnknownCommit,
    #[error("{0} is empty")]
    Empty(&'static str),
    #[error("{0} is over the limit")]
    TooLarge(&'static str),
    #[error("{0:?} is not a decision reference")]
    BadDecisionRef(String),
    #[error("finding {0} does not exist in the project")]
    UnknownFinding(Uuid),
    #[error("task {0} does not exist in the project")]
    UnknownTask(Uuid),
}

/// Whether `path` is relative and cannot leave the repository.
pub fn is_safe_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains(['\\', '\0'])
        && path.split('/').all(|segment| segment != "..")
}

fn is_decision_ref(value: &str) -> bool {
    let Some(rest) = value.strip_prefix("ARCH-") else {
        return false;
    };
    matches!(
        rest.as_bytes(),
        [a, b] | [a, b, b'a'..=b'z'] if a.is_ascii_digit() && b.is_ascii_digit()
    )
}

/// Checks one line range against the facts; `facts` is `None` when paths cannot be checked.
fn check_range(
    path: &str,
    start: u32,
    end: u32,
    facts: Option<&PackFacts>,
    errors: &mut Vec<PackError>,
) {
    if !is_safe_path(path) {
        errors.push(PackError::UnsafePath(path.to_owned()));
        return;
    }
    let ordered = start >= 1 && start <= end;
    if !ordered {
        errors.push(PackError::InvalidRange {
            path: path.to_owned(),
            start,
            end,
        });
    } else if end - start >= MAX_SPAN_LINES {
        errors.push(PackError::TooLarge("span"));
    }
    let Some(facts) = facts else { return };
    match facts.paths.get(path) {
        None | Some(PathFact::Absent) => errors.push(PackError::MissingPath(path.to_owned())),
        Some(PathFact::NotAFile) => errors.push(PackError::NotARegularFile(path.to_owned())),
        Some(&PathFact::File { lines }) if ordered && end > lines => {
            errors.push(PackError::RangeOutsideFile {
                path: path.to_owned(),
                end,
                line_count: lines,
            });
        }
        Some(PathFact::File { .. }) => {}
    }
}

/// Every rule the pack breaks, in the order of its fields.
pub fn validate_context_pack(doc: &ContextPackDoc, facts: &PackFacts) -> Vec<PackError> {
    let mut errors = Vec::new();
    if doc.schema_version != 1 {
        errors.push(PackError::UnsupportedSchema(doc.schema_version));
    }
    let same_revision = doc.source_revision == facts.run_source_revision;
    if !same_revision {
        errors.push(PackError::SourceRevisionMismatch {
            doc: doc.source_revision.clone(),
            run: facts.run_source_revision.clone(),
        });
    }
    if !facts.commit_exists {
        errors.push(PackError::UnknownCommit);
    }
    let readable = (same_revision && facts.commit_exists).then_some(facts);

    if doc.files.is_empty() {
        errors.push(PackError::Empty("files"));
    }
    if doc.files.len() > MAX_FILES {
        errors.push(PackError::TooLarge("files"));
    }
    for file in doc.files.iter().take(MAX_FILES) {
        check_range(
            &file.path,
            file.start_line,
            file.end_line,
            readable,
            &mut errors,
        );
        match file.why.trim().chars().count() {
            0 => errors.push(PackError::Empty("why")),
            len if len > MAX_WHY_CHARS => errors.push(PackError::TooLarge("why")),
            _ => {}
        }
    }
    if doc.conventions.len() > MAX_CONVENTIONS {
        errors.push(PackError::TooLarge("conventions"));
    }
    for convention in doc.conventions.iter().take(MAX_CONVENTIONS) {
        let line = convention.line;
        check_range(&convention.source_path, line, line, readable, &mut errors);
    }

    if doc.test_commands.is_empty() {
        errors.push(PackError::Empty("test_commands"));
    }
    if doc.test_commands.len() > MAX_COMMANDS {
        errors.push(PackError::TooLarge("test_commands"));
    }
    for command in doc.test_commands.iter().take(MAX_COMMANDS) {
        match command.trim().chars().count() {
            0 => errors.push(PackError::Empty("test_commands")),
            len if len > MAX_COMMAND_CHARS => errors.push(PackError::TooLarge("test_commands")),
            _ => {}
        }
    }
    errors.extend(
        doc.decisions
            .iter()
            .filter(|decision| !is_decision_ref(decision))
            .map(|decision| PackError::BadDecisionRef(decision.clone())),
    );
    errors.extend(
        doc.prior_findings
            .iter()
            .filter(|id| !facts.findings.contains(id))
            .map(|id| PackError::UnknownFinding(*id)),
    );
    errors.extend(
        doc.similar_tasks
            .iter()
            .filter(|id| !facts.tasks.contains(id))
            .map(|id| PackError::UnknownTask(*id)),
    );
    if serde_json::to_vec(doc).map_or(true, |bytes| bytes.len() > MAX_DOCUMENT_BYTES) {
        errors.push(PackError::TooLarge("document"));
    }
    errors
}
