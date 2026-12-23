//! A run shown on its pinned workflow graph, with its cost.

use chrono::{DateTime, Utc};
use olympus_domain::{
    domain::status::RunStatus,
    ids::{ProjectId, RunId, TaskId},
    workflow::{
        graph::WorkflowGraph,
        run_view::{GraphView, NodeView, StepRecord, node_views},
    },
};

use crate::{
    cost::{Breakdown, CostError, CostSource, PullRequestCost},
    reads::{PortalReads, ReadError},
};

#[derive(Debug, Clone, serde::Serialize)]
pub struct RunHeader {
    pub id: RunId,
    #[serde(skip)]
    pub task_id: TaskId,
    pub status: RunStatus,
    pub status_reason: Option<String>,
    pub workflow_key: String,
    pub workflow_revision: i32,
    pub semantics_version: i32,
    pub updated_at: DateTime<Utc>,
}

/// A run, its pinned graph and its steps as of one moment.
#[derive(Debug, Clone)]
pub struct RunSnapshot {
    pub run: RunHeader,
    pub graph: WorkflowGraph,
    pub steps: Vec<StepRecord>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct CostView {
    pub task_usd_micros: Option<u64>,
    pub run_usd_micros: Option<u64>,
    pub pull_requests: Vec<PullRequestCost>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_usage: Option<Breakdown>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_usage: Option<Breakdown>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct RunGraphView {
    pub run: RunHeader,
    pub graph: GraphView,
    pub nodes: Vec<NodeView>,
    pub cost: CostView,
}

#[derive(Debug, thiserror::Error)]
pub enum RunGraphError {
    #[error(transparent)]
    Read(#[from] ReadError),
    #[error(transparent)]
    Cost(#[from] CostError),
}

/// `None` when the project has no such run.
pub async fn run_graph(
    reads: &dyn PortalReads,
    cost: &dyn CostSource,
    project: ProjectId,
    run: RunId,
) -> Result<Option<RunGraphView>, RunGraphError> {
    let Some(snapshot) = reads.run_snapshot(project, run).await? else {
        return Ok(None);
    };
    let task = snapshot.run.task_id;
    let (task_usd_micros, task_usage) = match cost.task_costs(project, &[task]).await?.remove(&task)
    {
        Some(found) => (found.usd_micros, found.usage),
        None => (None, None),
    };
    let (run_usd_micros, pull_requests, run_usage) = match cost.run_cost(project, run).await? {
        Some(found) => (found.run_usd_micros, found.pull_requests, found.usage),
        None => (None, Vec::new(), None),
    };
    Ok(Some(RunGraphView {
        graph: GraphView::from(&snapshot.graph),
        nodes: node_views(&snapshot.graph, snapshot.run.status, &snapshot.steps),
        run: snapshot.run,
        cost: CostView {
            task_usd_micros,
            run_usd_micros,
            pull_requests,
            task_usage,
            run_usage,
        },
    }))
}
