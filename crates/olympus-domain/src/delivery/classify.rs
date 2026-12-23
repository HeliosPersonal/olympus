//! Which kind of failure a verdict and its findings show.

use crate::{
    agent_contract::{FindingSeverity, Responsible},
    evidence::ExitKind,
};

/// Kinds of finding that say nothing about a failure; the gate handles a scope change itself.
const SCOPE_KINDS: [&str; 2] = ["out_of_scope", "scope_change_requested"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureCategory {
    Implementation,
    Qa,
    Environment,
    Requirement,
}

impl FailureCategory {
    /// The category of a value of the `category` column.
    pub fn from_column(value: &str) -> Option<Self> {
        [
            Self::Implementation,
            Self::Qa,
            Self::Environment,
            Self::Requirement,
        ]
        .into_iter()
        .find(|category| category.as_str() == value)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Implementation => "implementation",
            Self::Qa => "qa",
            Self::Environment => "environment",
            Self::Requirement => "requirement",
        }
    }
}

impl From<Responsible> for FailureCategory {
    fn from(responsible: Responsible) -> Self {
        match responsible {
            Responsible::Developer => Self::Implementation,
            Responsible::Qa => Self::Qa,
            Responsible::Environment => Self::Environment,
            Responsible::Requirement => Self::Requirement,
        }
    }
}

/// What the current verdict of the run says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerdictInput {
    Passing,
    Failing,
    Missing,
    Stale,
}

/// The part of a finding that decides where it goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindingLite {
    pub kind: String,
    pub severity: FindingSeverity,
    pub responsible: Option<Responsible>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Classification {
    Pass,
    Category(FailureCategory),
    Ambiguous(&'static str),
}

/// The first rule that matches: no usable verdict, an environment exit, the responsible of the
/// blocking findings, a failure that nothing explains, else a pass.
pub fn classify(
    verdict: VerdictInput,
    exits: &[ExitKind],
    findings: &[FindingLite],
) -> Classification {
    if matches!(verdict, VerdictInput::Missing | VerdictInput::Stale) {
        return Classification::Ambiguous("stale_or_missing_verdict");
    }
    let environment = |exit: &ExitKind| {
        matches!(
            exit,
            ExitKind::InfraError | ExitKind::Timeout | ExitKind::MissingToolchain
        )
    };
    if exits.iter().any(environment) {
        return Classification::Category(FailureCategory::Environment);
    }
    let blocking = findings.iter().filter(|finding| {
        finding.severity == FindingSeverity::Blocking
            && !SCOPE_KINDS.contains(&finding.kind.as_str())
    });
    let Some(responsible) = blocking
        .map(|finding| finding.responsible)
        .collect::<Option<Vec<_>>>()
    else {
        return Classification::Ambiguous("unattributed_finding");
    };
    match responsible.split_first() {
        Some((first, rest)) if rest.iter().all(|other| other == first) => {
            Classification::Category((*first).into())
        }
        Some(_) => Classification::Ambiguous("conflicting_responsibility"),
        None if verdict == VerdictInput::Failing => {
            Classification::Ambiguous("unattributed_failure")
        }
        None => Classification::Pass,
    }
}
