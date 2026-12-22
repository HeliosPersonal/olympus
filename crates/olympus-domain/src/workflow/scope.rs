//! Which paths each role may change, and which the QA role may read.

use super::{analyst_brief::DeclaredInterface, context_pack::is_safe_path, roles::Role};

/// The paths that belong to QA.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeRules {
    /// Repository-relative prefixes ending in `/`, or exact file paths.
    pub qa_paths: Vec<String>,
}

impl ScopeRules {
    pub fn default_acceptance() -> Self {
        Self {
            qa_paths: vec!["tests/acceptance/".to_owned()],
        }
    }

    pub fn is_qa_path(&self, path: &str) -> bool {
        self.qa_paths.iter().any(|rule| {
            if rule.ends_with('/') {
                path.starts_with(rule.as_str())
            } else {
                path == rule
            }
        })
    }
}

/// One entry of a diff between two commits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedPath {
    /// The git status letter: `A`, `M`, `D`, `R`, `C` or `T`.
    pub status: char,
    pub path: String,
    /// The source of a rename or copy.
    pub old_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ScopeViolation {
    #[error("the developer changed the QA path {0:?}")]
    DeveloperTouchedQaPath(String),
    #[error("{0:?} is outside the scope of the role")]
    QaTouchedOutsideScope(String),
    #[error("unsafe path {0:?}")]
    UnsafePath(String),
    #[error("{0:?} is not a declared interface")]
    UndeclaredInterfaceRead(String),
}

/// Returns every violation of the changes a role made.
pub fn check_changes(
    rules: &ScopeRules,
    role: Role,
    changed: &[ChangedPath],
) -> Result<(), Vec<ScopeViolation>> {
    let violations: Vec<ScopeViolation> = changed
        .iter()
        .filter_map(|change| violation(rules, role, change))
        .collect();
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations)
    }
}

fn violation(rules: &ScopeRules, role: Role, change: &ChangedPath) -> Option<ScopeViolation> {
    // A rename changes both its source and its destination.
    let mut paths = std::iter::once(change.path.as_str()).chain(change.old_path.as_deref());
    if let Some(path) = paths.clone().find(|path| !is_safe_path(path)) {
        return Some(ScopeViolation::UnsafePath(path.to_owned()));
    }
    match role {
        Role::Developer => paths
            .find(|path| rules.is_qa_path(path))
            .map(|path| ScopeViolation::DeveloperTouchedQaPath(path.to_owned())),
        Role::Qa => paths
            .find(|path| !rules.is_qa_path(path))
            .map(|path| ScopeViolation::QaTouchedOutsideScope(path.to_owned())),
        Role::Explorer | Role::Analyst | Role::Oracle => {
            Some(ScopeViolation::QaTouchedOutsideScope(change.path.clone()))
        }
    }
}

/// QA may read only the files that the brief declares as interfaces.
pub fn declared_interface_read(
    interfaces: &[DeclaredInterface],
    path: &str,
) -> Result<(), ScopeViolation> {
    if interfaces.iter().any(|interface| interface.path == path) {
        Ok(())
    } else {
        Err(ScopeViolation::UndeclaredInterfaceRead(path.to_owned()))
    }
}
