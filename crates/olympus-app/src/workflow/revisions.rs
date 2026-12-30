//! Port of the workflow revisions the owner reads and publishes.

use async_trait::async_trait;
use olympus_domain::{
    domain::{actor::Actor, status::NodeKind},
    ids::ProjectId,
    workflow::graph::{EdgeKind, GraphNode, WorkflowGraph},
};

use crate::execution::AdapterError;

#[derive(Debug, Clone)]
pub struct PublishedWorkflow {
    pub revision: i32,
    pub graph: WorkflowGraph,
}

#[derive(Debug, thiserror::Error)]
pub enum WorkflowError {
    #[error("project not found")]
    ProjectNotFound,
    #[error("another revision was published")]
    Conflict { current: i32 },
    #[error("invalid graph: {0:?}")]
    Invalid(Vec<String>),
    #[error("workflow revisions: {0}")]
    Adapter(AdapterError),
}

#[async_trait]
pub trait WorkflowRevisions: Send + Sync {
    /// The newest revision of the key, if the project has one.
    async fn latest(
        &self,
        project: ProjectId,
        workflow_key: &str,
    ) -> Result<Option<PublishedWorkflow>, WorkflowError>;
    /// Adds the revision after `expected_revision`. Earlier revisions, and the runs pinned to
    /// them, never change.
    async fn publish(
        &self,
        project: ProjectId,
        workflow_key: &str,
        expected_revision: i32,
        graph: WorkflowGraph,
        actor: &Actor,
    ) -> Result<PublishedWorkflow, WorkflowError>;
}

fn is_production_approval(node: &GraphNode) -> bool {
    node.kind == NodeKind::Human
        && matches!(
            node.config["approval_scope"].as_str(),
            Some("production" | "rollback")
        )
}

/// The `deploy` operations that no production approval leads to directly. A published graph
/// has none: an edit must not remove the approval of a release.
pub fn unapproved_deploys(graph: &WorkflowGraph) -> Vec<String> {
    let approved = |deploy: &str| {
        graph
            .edges
            .iter()
            .filter(|edge| edge.kind == EdgeKind::Next && edge.to == deploy)
            .any(|edge| {
                graph
                    .nodes
                    .iter()
                    .any(|node| node.key == edge.from && is_production_approval(node))
            })
    };
    graph
        .nodes
        .iter()
        .filter(|node| node.kind == NodeKind::Operation && node.config["operation"] == "deploy")
        .filter(|node| !approved(&node.key))
        .map(|node| format!("deploy without a production approval: {}", node.key))
        .collect()
}
