use crate::ids::{ArtifactId, ProjectId};

/// Directory of the artifact root that holds the objects, one file per [`StorageKey`].
pub const OBJECTS_DIR: &str = "objects";

/// Validated object location `projects/<project uuid>/artifacts/<artifact uuid>`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StorageKey(String);

#[derive(Debug, thiserror::Error)]
#[error("invalid storage key")]
pub struct InvalidStorageKey;

impl StorageKey {
    pub fn new(project: ProjectId, artifact: ArtifactId) -> Self {
        Self(format!("projects/{}/artifacts/{}", project.0, artifact.0))
    }

    pub fn parse(value: &str) -> Result<Self, InvalidStorageKey> {
        let mut parts = value.split('/');
        let (Some("projects"), Some(project), Some("artifacts"), Some(artifact), None) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            return Err(InvalidStorageKey);
        };
        let project: uuid::Uuid = project.parse().map_err(|_| InvalidStorageKey)?;
        let artifact: uuid::Uuid = artifact.parse().map_err(|_| InvalidStorageKey)?;
        let canonical = Self(format!("projects/{project}/artifacts/{artifact}"));
        if canonical.0 == value {
            Ok(canonical)
        } else {
            Err(InvalidStorageKey)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}
