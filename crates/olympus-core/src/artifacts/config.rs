//! Artifact storage settings read from the environment at startup (T8).

use std::path::PathBuf;

const ROOT_VAR: &str = "OLYMPUS_ARTIFACT_ROOT";
const MAX_BYTES_VAR: &str = "OLYMPUS_ARTIFACT_MAX_BYTES";
const DEFAULT_MAX_BYTES: u64 = 268_435_456;
const MAX_BYTES_LIMIT: u64 = 4_294_967_296;

/// Errors raised while reading the artifact settings.
#[derive(Debug, thiserror::Error)]
pub enum ArtifactConfigError {
    #[error("{var} is required")]
    Missing { var: &'static str },
    #[error("{var} has invalid value '{value}': {reason}")]
    Invalid {
        var: &'static str,
        value: String,
        reason: String,
    },
    #[error("{var} must be between 1 and {MAX_BYTES_LIMIT}, got {value}")]
    OutOfRange { var: &'static str, value: u64 },
    #[error("{var} '{path}' is not a writable directory: {reason}")]
    NotWritable {
        var: &'static str,
        path: String,
        reason: String,
    },
}

/// Settings for the artifact store and the upload size limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactSettings {
    pub root: PathBuf,
    pub max_bytes: u64,
}

impl ArtifactSettings {
    /// Reads the settings through `lookup`, which returns `None` for unset variables.
    pub fn from_lookup(
        lookup: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Self, ArtifactConfigError> {
        let raw_root = lookup(ROOT_VAR)
            .filter(|value| !value.trim().is_empty())
            .ok_or(ArtifactConfigError::Missing { var: ROOT_VAR })?;
        let root = PathBuf::from(&raw_root);
        let not_writable = |reason: String| ArtifactConfigError::NotWritable {
            var: ROOT_VAR,
            path: raw_root.clone(),
            reason,
        };
        let metadata = std::fs::metadata(&root).map_err(|e| not_writable(e.to_string()))?;
        if !metadata.is_dir() {
            return Err(not_writable("not a directory".to_owned()));
        }
        let probe = root.join(format!(".olympus-write-probe-{}", std::process::id()));
        std::fs::write(&probe, b"").map_err(|e| not_writable(e.to_string()))?;
        let _ = std::fs::remove_file(&probe);

        let max_bytes = match lookup(MAX_BYTES_VAR) {
            None => DEFAULT_MAX_BYTES,
            Some(raw) => {
                let value: u64 = raw
                    .trim()
                    .parse()
                    .map_err(|_| ArtifactConfigError::Invalid {
                        var: MAX_BYTES_VAR,
                        value: raw.clone(),
                        reason: "expected a positive integer".to_owned(),
                    })?;
                if !(1..=MAX_BYTES_LIMIT).contains(&value) {
                    return Err(ArtifactConfigError::OutOfRange {
                        var: MAX_BYTES_VAR,
                        value,
                    });
                }
                value
            }
        };
        Ok(Self { root, max_bytes })
    }
}
