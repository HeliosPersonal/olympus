//! Port of published role profile revisions.

use async_trait::async_trait;
use olympus_domain::{
    domain::actor::Actor,
    ids::ProjectId,
    profiles::{NewProfile, ProfileProblem, ProfileRevision},
};

use crate::execution::AdapterError;

#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("invalid profile: {0:?}")]
    Invalid(Vec<ProfileProblem>),
    #[error("role profiles: {0}")]
    Adapter(AdapterError),
}

#[async_trait]
pub trait RoleProfiles: Send + Sync {
    /// Stores the next revision of the profile key; earlier revisions never change.
    async fn publish(
        &self,
        actor: &Actor,
        new: NewProfile,
    ) -> Result<ProfileRevision, ProfileError>;
    async fn latest(
        &self,
        project: ProjectId,
        profile_key: &str,
    ) -> Result<Option<ProfileRevision>, ProfileError>;
}
