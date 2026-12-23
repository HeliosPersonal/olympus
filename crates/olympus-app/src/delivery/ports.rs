//! Ports of the agent delivery.

use async_trait::async_trait;
use olympus_domain::{domain::actor::Actor, ids::ProjectId};

use crate::execution::AdapterError;

#[derive(Debug, thiserror::Error)]
pub enum AdminError {
    #[error("unknown project")]
    UnknownProject,
    #[error("invalid repository")]
    InvalidRepository,
    #[error("invalid CI workflow")]
    InvalidWorkflow,
    #[error(transparent)]
    Adapter(AdapterError),
}

/// What an operator sets up before a project can use the agent delivery.
#[async_trait]
pub trait DeliveryAdmin: Send + Sync {
    /// Publishes the agent delivery graph as the next revision of the workflow `default`,
    /// unless the newest revision is that graph. Returns the project, the newest revision and
    /// whether this call added it.
    async fn publish_agent_workflow(
        &self,
        actor: &Actor,
        slug: &str,
    ) -> Result<(ProjectId, i32, bool), AdminError>;

    /// Sets the repository of the project and its CI workflow file, replacing earlier ones.
    async fn set_repository(
        &self,
        actor: &Actor,
        slug: &str,
        repository: &str,
        ci_workflow: &str,
    ) -> Result<ProjectId, AdminError>;
}
