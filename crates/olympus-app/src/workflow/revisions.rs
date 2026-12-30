//! Port of the workflow revisions the owner reads and publishes.

use async_trait::async_trait;
use olympus_domain::{
    domain::{actor::Actor, status::NodeKind},
    ids::ProjectId,
    workflow::{
        graph::{EdgeKind, GraphNode, WorkflowGraph},
        roles::Role,
    },
};
use std::collections::HashSet;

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

const OPERATIONS: [&str; 5] = [
    "paired_verification",
    "ci",
    "merge",
    "candidate_build",
    "deploy",
];

/// What has to run before a merge. The delivery decides its gates by these exact keys.
const BEFORE_MERGE: [(NodeKind, &str); 5] = [
    (NodeKind::Operation, "paired_verification"),
    (NodeKind::Gate, "gate_implementation"),
    (NodeKind::Gate, "gate_tests"),
    (NodeKind::Operation, "ci"),
    (NodeKind::Gate, "ci_gate"),
];

/// What the owner's publish refuses beyond the shape of the graph: a block the orchestrator
/// cannot run, and an edit that removes a check before a merge or a release.
pub fn publish_problems(graph: &WorkflowGraph) -> Vec<String> {
    let mut problems = unknown_blocks(graph);
    problems.extend(unchecked_merges(graph));
    problems.extend(unapproved_deploys(graph));
    problems
}

fn operation(node: &GraphNode) -> Option<&str> {
    (node.kind == NodeKind::Operation)
        .then(|| node.config["operation"].as_str())
        .flatten()
}

fn unknown_blocks(graph: &WorkflowGraph) -> Vec<String> {
    graph
        .nodes
        .iter()
        .filter_map(|node| match node.kind {
            NodeKind::Agent => node
                .role
                .as_deref()
                .is_none_or(|role| role.parse::<Role>().is_err())
                .then(|| format!("unknown agent role: {}", node.key)),
            NodeKind::Operation => operation(node)
                .is_none_or(|name| !OPERATIONS.contains(&name))
                .then(|| format!("unknown operation: {}", node.key)),
            _ => None,
        })
        .collect()
}

/// The nodes that always finish before `key` starts.
fn ancestors<'a>(graph: &'a WorkflowGraph, key: &str) -> Vec<&'a GraphNode> {
    let mut seen = HashSet::new();
    let mut pending = vec![key];
    while let Some(to) = pending.pop() {
        for edge in &graph.edges {
            if edge.kind == EdgeKind::Next && edge.to == to && seen.insert(edge.from.as_str()) {
                pending.push(&edge.from);
            }
        }
    }
    graph
        .nodes
        .iter()
        .filter(|node| seen.contains(node.key.as_str()))
        .collect()
}

fn unchecked_merges(graph: &WorkflowGraph) -> Vec<String> {
    let mut problems = Vec::new();
    for merge in graph.nodes.iter().filter(|n| operation(n) == Some("merge")) {
        let earlier = ancestors(graph, &merge.key);
        for (kind, name) in BEFORE_MERGE {
            let found = earlier.iter().any(|node| {
                if kind == NodeKind::Gate {
                    node.kind == kind && node.key == name
                } else {
                    operation(node) == Some(name)
                }
            });
            if !found {
                let what = if kind == NodeKind::Gate {
                    "gate"
                } else {
                    "operation"
                };
                problems.push(format!("merge needs an earlier {what} {name}"));
            }
        }
        let reviewed = ancestors(graph, "gate_implementation")
            .iter()
            .any(|node| node.kind == NodeKind::Agent && node.role.as_deref() == Some("oracle"));
        if !reviewed {
            problems.push("merge needs an oracle review before gate_implementation".to_owned());
        }
    }
    problems
}

/// The `deploy` operations that no production approval leads to directly. A published graph
/// has none: an edit must not remove the approval of a release.
fn unapproved_deploys(graph: &WorkflowGraph) -> Vec<String> {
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
