//! Migration-directory helpers for the tests that compare against `migrations/` (AC-13, T13).
//! Included with `#[path]` only by the tests that use them, so no test binary carries dead helpers.

use std::path::{Path, PathBuf};

pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root must exist")
}

pub fn migrations_dir() -> PathBuf {
    repo_root().join("migrations")
}

/// Versions of the files in `migrations/`, sorted.
pub fn migration_versions() -> Vec<i64> {
    let mut versions: Vec<i64> = std::fs::read_dir(migrations_dir())
        .expect("migrations directory")
        .map(|entry| {
            entry
                .expect("directory entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| name.ends_with(".sql"))
        .map(|name| {
            name.split('_')
                .next()
                .expect("version prefix")
                .parse()
                .expect("numeric version")
        })
        .collect();
    versions.sort_unstable();
    versions
}
