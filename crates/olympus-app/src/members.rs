//! Port of member administration.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_domain::ids::{MemberId, ProjectId};

/// An observer to create, with the projects it may read.
#[derive(Debug, Clone)]
pub struct NewObserver {
    pub issuer: String,
    pub subject: String,
    pub display_name: String,
    pub project_ids: Vec<ProjectId>,
}

/// Failure of the member port.
#[derive(Debug, thiserror::Error)]
pub enum MemberError {
    #[error("invalid project")]
    InvalidProject,
    #[error("member not found")]
    NotFound,
    #[error("owner is immutable")]
    OwnerImmutable,
    /// The message is the adapter error's own.
    #[error(transparent)]
    Other(Box<dyn std::error::Error + Send + Sync>),
}

/// Writes on members by the owner, one transaction with its audit event each.
#[async_trait]
pub trait MemberAdmin: Send + Sync {
    async fn create_observer(
        &self,
        owner: MemberId,
        member: NewObserver,
        now: DateTime<Utc>,
    ) -> Result<MemberId, MemberError>;
    /// Revokes an observer and its sessions.
    async fn revoke(
        &self,
        owner: MemberId,
        member: MemberId,
        now: DateTime<Utc>,
    ) -> Result<(), MemberError>;
    /// Replaces the project grants of an observer.
    async fn set_observer_projects(
        &self,
        owner: MemberId,
        member: MemberId,
        projects: Vec<ProjectId>,
        now: DateTime<Utc>,
    ) -> Result<(), MemberError>;
}
