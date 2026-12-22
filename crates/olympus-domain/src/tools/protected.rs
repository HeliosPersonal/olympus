//! The paths whose changes the owner reviews.

use std::{collections::BTreeSet, sync::LazyLock};

use crate::workflow::scope::ChangedPath;

/// The one list of protected paths, which the CI guard reads too.
const DEFAULT: &str = include_str!("../../../../deploy/release/protected-paths.json");
const WORKFLOWS: &str = "/.github/workflows/**";

static DEFAULT_PATTERNS: LazyLock<Vec<String>> = LazyLock::new(|| {
    serde_json::from_str(DEFAULT).expect("the built-in protected list is a JSON array of strings")
});

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid protected path pattern {0:?}")]
pub struct InvalidPattern(pub String);

/// The default list plus the patterns of one project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtectedPaths {
    patterns: Vec<String>,
}

impl ProtectedPaths {
    pub fn new(project_patterns: &[String]) -> Result<Self, InvalidPattern> {
        if let Some(bad) = project_patterns.iter().find(|pattern| !is_valid(pattern)) {
            return Err(InvalidPattern(bad.clone()));
        }
        let mut patterns = DEFAULT_PATTERNS.clone();
        patterns.extend_from_slice(project_patterns);
        Ok(Self { patterns })
    }

    /// Matching ignores ASCII case.
    pub fn matches(&self, path: &str) -> bool {
        self.patterns.iter().any(|pattern| matches(pattern, path))
    }

    /// The protected paths of the changes, sorted and unique.
    pub fn changed(&self, changes: &[ChangedPath]) -> Vec<String> {
        touched(changes, |path| self.matches(path))
    }
}

/// The changed CI workflow files, sorted and unique.
pub fn workflow_changes(changes: &[ChangedPath]) -> Vec<String> {
    touched(changes, |path| matches(WORKFLOWS, path))
}

/// A rename or copy counts with both of its paths.
fn touched(changes: &[ChangedPath], matching: impl Fn(&str) -> bool) -> Vec<String> {
    changes
        .iter()
        .flat_map(|change| std::iter::once(&change.path).chain(&change.old_path))
        .filter(|path| matching(path))
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn is_valid(pattern: &str) -> bool {
    let rest = pattern
        .strip_prefix('/')
        .or_else(|| pattern.strip_prefix("**/"));
    (2..=200).contains(&pattern.len())
        && pattern
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._*/-".contains(&b))
        && !pattern.bytes().all(|b| b == b'*' || b == b'/')
        && rest.is_some_and(|rest| rest.split('/').all(|part| !matches!(part, "" | "." | "..")))
}

/// A leading `/` anchors at the root and a `**` segment stands for any number of segments.
fn matches(pattern: &str, path: &str) -> bool {
    let path: Vec<String> = path.split('/').map(str::to_ascii_lowercase).collect();
    // `reached[n]`: the pattern so far matches the first `n` segments of the path.
    let mut reached = vec![false; path.len() + 1];
    reached[0] = true;
    for segment in pattern.trim_start_matches('/').split('/') {
        if segment == "**" {
            let first = reached.iter().position(|hit| *hit).unwrap_or(reached.len());
            reached[first..].fill(true);
        } else {
            let segment = segment.to_ascii_lowercase();
            for n in (0..path.len()).rev() {
                reached[n + 1] = reached[n] && wildcard(segment.as_bytes(), path[n].as_bytes());
            }
            reached[0] = false;
        }
    }
    reached[path.len()]
}

/// `*` stands for any characters of one segment.
fn wildcard(pattern: &[u8], text: &[u8]) -> bool {
    let (mut p, mut t) = (0, 0);
    // The last `*` and the text position that it was tried up to.
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        if pattern.get(p) == Some(&b'*') {
            star = Some((p, t));
            p += 1;
        } else if pattern.get(p) == Some(&text[t]) {
            p += 1;
            t += 1;
        } else if let Some((at, taken)) = star {
            p = at + 1;
            t = taken + 1;
            star = Some((at, t));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|b| *b == b'*')
}
