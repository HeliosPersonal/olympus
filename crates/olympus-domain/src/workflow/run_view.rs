//! The read model of one run on its workflow graph: node states, the active step, rework
//! iterations and joins.

use crate::{
    domain::status::{NodeKind, RunStatus, StepStatus},
    ids::StepId,
    workflow::graph::{EdgeKind, GraphEdge, GraphNode, WorkflowGraph},
};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeState {
    Pending,
    Ready,
    Running,
    Waiting,
    Succeeded,
    Failed,
    Rejected,
    Blocked,
    Cancelled,
}

/// One step row of a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StepRecord {
    pub step_id: StepId,
    pub node_key: String,
    pub iteration: i32,
    pub status: StepStatus,
    pub attempt_count: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IterationView {
    pub iteration: i32,
    pub step_id: StepId,
    pub status: StepStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReworkView {
    pub max_iterations: u32,
    pub used: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JoinView {
    pub required: usize,
    pub succeeded: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NodeView {
    pub node_key: String,
    pub state: NodeState,
    pub iteration: i32,
    pub attempt_count: i32,
    pub is_active: bool,
    pub iterations: Vec<IterationView>,
    pub rework: Option<ReworkView>,
    pub join: Option<JoinView>,
}

/// A graph node as published to a reader: without its config.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GraphNodeDef {
    pub key: String,
    pub kind: NodeKind,
    pub title: String,
    pub role: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GraphView {
    pub schema_version: u16,
    pub nodes: Vec<GraphNodeDef>,
    pub edges: Vec<GraphEdge>,
}

impl From<&WorkflowGraph> for GraphView {
    fn from(graph: &WorkflowGraph) -> Self {
        Self {
            schema_version: graph.schema_version,
            nodes: graph
                .nodes
                .iter()
                .map(|node| GraphNodeDef {
                    key: node.key.clone(),
                    kind: node.kind,
                    title: node.title.clone(),
                    role: node.role.clone(),
                })
                .collect(),
            edges: graph.edges.clone(),
        }
    }
}

/// One view per graph node, in graph node order.
pub fn node_views(graph: &WorkflowGraph, run: RunStatus, steps: &[StepRecord]) -> Vec<NodeView> {
    let mut views: Vec<NodeView> = graph
        .nodes
        .iter()
        .map(|node| node_view(graph, node, steps))
        .collect();
    mark_active(&mut views, run);
    views
}

/// The node's steps by ascending iteration.
fn history<'a>(steps: &'a [StepRecord], key: &str) -> Vec<&'a StepRecord> {
    let mut found: Vec<_> = steps.iter().filter(|step| step.node_key == key).collect();
    found.sort_by_key(|step| step.iteration);
    found
}

fn node_view(graph: &WorkflowGraph, node: &GraphNode, steps: &[StepRecord]) -> NodeView {
    let history = history(steps, &node.key);
    let latest = history.last();
    let iteration = latest.map_or(0, |step| step.iteration);
    NodeView {
        node_key: node.key.clone(),
        state: latest.map_or(NodeState::Pending, |step| state_of(step.status)),
        iteration,
        attempt_count: history.iter().map(|step| step.attempt_count).sum(),
        is_active: false,
        iterations: history
            .iter()
            .map(|step| IterationView {
                iteration: step.iteration,
                step_id: step.step_id,
                status: step.status,
            })
            .collect(),
        rework: graph
            .edges
            .iter()
            .find(|edge| edge.kind == EdgeKind::Rework && edge.to == node.key)
            .map(|edge| ReworkView {
                max_iterations: edge.max_iterations.unwrap_or(0),
                used: iteration,
            }),
        join: (node.kind == NodeKind::Join).then(|| join_view(graph, &node.key, steps)),
    }
}

fn join_view(graph: &WorkflowGraph, key: &str, steps: &[StepRecord]) -> JoinView {
    let sources: Vec<&str> = graph
        .edges
        .iter()
        .filter(|edge| edge.kind == EdgeKind::Next && edge.to == key)
        .map(|edge| edge.from.as_str())
        .collect();
    JoinView {
        required: sources.len(),
        succeeded: sources
            .iter()
            .filter(|source| {
                history(steps, source)
                    .last()
                    .is_some_and(|step| step.status == StepStatus::Succeeded)
            })
            .count(),
    }
}

fn state_of(status: StepStatus) -> NodeState {
    match status {
        StepStatus::Pending => NodeState::Pending,
        StepStatus::Ready => NodeState::Ready,
        StepStatus::Claimed => NodeState::Running,
        StepStatus::Blocked => NodeState::Blocked,
        StepStatus::Waiting => NodeState::Waiting,
        StepStatus::Succeeded => NodeState::Succeeded,
        StepStatus::Failed => NodeState::Failed,
        StepStatus::Rejected => NodeState::Rejected,
        StepStatus::Cancelled => NodeState::Cancelled,
    }
}

/// Every running node is active; without one, the first waiting node, else the first ready one.
fn mark_active(views: &mut [NodeView], run: RunStatus) {
    if matches!(
        run,
        RunStatus::Succeeded | RunStatus::Failed | RunStatus::Cancelled
    ) {
        return;
    }
    for view in views.iter_mut() {
        view.is_active = view.state == NodeState::Running;
    }
    if views.iter().any(|view| view.is_active) {
        return;
    }
    let first = [NodeState::Waiting, NodeState::Ready]
        .into_iter()
        .find_map(|state| views.iter().position(|view| view.state == state));
    if let Some(index) = first {
        views[index].is_active = true;
    }
}
