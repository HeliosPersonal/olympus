//! Where the mirrors and the worktrees live.

use std::{
    error::Error,
    fmt,
    path::{Component, PathBuf},
};

const REPO_CACHE: &str = "OLYMPUS_REPO_CACHE";
const WORKTREE_ROOT: &str = "OLYMPUS_WORKTREE_ROOT";
const BUNDLE_MAX_BYTES: &str = "OLYMPUS_BUNDLE_MAX_BYTES";
const DEFAULT_BUNDLE_MAX_BYTES: u64 = 200 * 1024 * 1024;
const BUNDLE_LIMITS: std::ops::RangeInclusive<u64> = 1024 * 1024..=1024 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeSettings {
    /// One bare repository `<project slug>.git` per project.
    pub repo_cache: PathBuf,
    /// Holds `<run id>-developer` and `<run id>-qa`.
    pub worktree_root: PathBuf,
    pub bundle_max_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsError {
    Missing(&'static str),
    Invalid(&'static str),
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(name) => write!(f, "{name} is not set"),
            Self::Invalid(name) => write!(f, "{name} is invalid"),
        }
    }
}

impl Error for SettingsError {}

impl WorktreeSettings {
    pub fn from_lookup(get: &dyn Fn(&str) -> Option<String>) -> Result<Self, SettingsError> {
        let repo_cache = directory(get, REPO_CACHE)?;
        let worktree_root = directory(get, WORKTREE_ROOT)?;
        // `starts_with` compares whole path components.
        if repo_cache.starts_with(&worktree_root) || worktree_root.starts_with(&repo_cache) {
            return Err(SettingsError::Invalid(WORKTREE_ROOT));
        }
        let bundle_max_bytes = match get(BUNDLE_MAX_BYTES) {
            None => DEFAULT_BUNDLE_MAX_BYTES,
            Some(raw) => raw
                .parse()
                .ok()
                .filter(|limit| BUNDLE_LIMITS.contains(limit))
                .ok_or(SettingsError::Invalid(BUNDLE_MAX_BYTES))?,
        };
        Ok(Self {
            repo_cache,
            worktree_root,
            bundle_max_bytes,
        })
    }
}

fn directory(
    get: &dyn Fn(&str) -> Option<String>,
    name: &'static str,
) -> Result<PathBuf, SettingsError> {
    let path = PathBuf::from(get(name).ok_or(SettingsError::Missing(name))?);
    if !path.is_absolute() || path.components().any(|part| part == Component::ParentDir) {
        return Err(SettingsError::Invalid(name));
    }
    Ok(path)
}
