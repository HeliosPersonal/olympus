//! Port of project registration.

use async_trait::async_trait;
use olympus_domain::{domain::actor::Actor, ids::ProjectId};

use crate::execution::AdapterError;

#[derive(Debug, thiserror::Error)]
pub enum ProjectError {
    #[error("invalid slug")]
    InvalidSlug,
    #[error("invalid name")]
    InvalidName,
    #[error(transparent)]
    Other(AdapterError),
}

#[async_trait]
pub trait ProjectRegistry: Send + Sync {
    /// Creates the project with its default workflow. The flag is false for an existing slug,
    /// which is left as it is.
    async fn register(
        &self,
        slug: &str,
        name: &str,
        actor: &Actor,
    ) -> Result<(ProjectId, bool), ProjectError>;
}
