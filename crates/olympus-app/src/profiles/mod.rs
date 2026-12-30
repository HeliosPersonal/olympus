//! Port of published role profile revisions.

use async_trait::async_trait;
use olympus_domain::{
    agent_contract::Effort,
    domain::actor::Actor,
    ids::ProjectId,
    profiles::{NewProfile, ProfileProblem, ProfileRevision},
    workflow::roles::Role,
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

/// What the owner changes in a profile. Tools, budget and failover are not here, so an edit
/// never widens what a role may do.
#[derive(Debug, Clone)]
pub struct ProfileEdit {
    pub model: String,
    pub effort: Option<Effort>,
    pub instructions: String,
}

#[derive(Debug, thiserror::Error)]
pub enum EditError {
    #[error("project not found")]
    ProjectNotFound,
    #[error("the role has no published profile")]
    Missing,
    #[error("another revision was published")]
    Conflict { current: i32 },
    #[error("invalid profile: {0:?}")]
    Invalid(Vec<ProfileProblem>),
    #[error("role profiles: {0}")]
    Adapter(AdapterError),
}

/// The profiles the owner reads and edits. A role's profile has the role's name as its key.
#[async_trait]
pub trait ProfileEditor: Send + Sync {
    /// The latest profile of each of `roles`, in their order.
    async fn latest_by_role(
        &self,
        project: ProjectId,
        roles: &[Role],
    ) -> Result<Vec<Option<ProfileRevision>>, EditError>;
    /// Stores the revision after `expected_revision` with the edited values and the rest copied.
    async fn republish(
        &self,
        actor: &Actor,
        project: ProjectId,
        role: Role,
        expected_revision: i32,
        edit: ProfileEdit,
    ) -> Result<ProfileRevision, EditError>;
}
