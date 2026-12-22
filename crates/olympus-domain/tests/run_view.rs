//! Run graph read model: node states, the active node and join progress (rust-core T15).

use olympus_domain::{
    domain::status::{RunStatus, StepStatus},
    ids::StepId,
    workflow::{
        graph::WorkflowGraph,
        run_view::{JoinView, NodeState, NodeView, StepRecord, node_views},
    },
};
use uuid::Uuid;

const DEFAULT_KEYS: [&str; 10] = [
    "context",
    "analysis",
    "developer",
    "qa",
    "join_dev_qa",
    "oracle_review",
    "oracle_gate",
    "ci",
    "approval",
    "deploy",
];

/// A first-iteration step row of `key` with one attempt.
fn step(key: &str, status: StepStatus) -> StepRecord {
    StepRecord {
        step_id: StepId::from_uuid(Uuid::from_u128(1)),
        node_key: key.into(),
        iteration: 0,
        status,
        attempt_count: 1,
    }
}

fn view<'a>(views: &'a [NodeView], key: &str) -> &'a NodeView {
    views
        .iter()
        .find(|v| v.node_key == key)
        .unwrap_or_else(|| panic!("node {key} missing"))
}

fn active(views: &[NodeView]) -> Vec<&str> {
    views
        .iter()
        .filter(|v| v.is_active)
        .map(|v| v.node_key.as_str())
        .collect()
}

#[test]
fn state_mapping() {
    let graph = WorkflowGraph::default_graph();
    let cases = [
        (StepStatus::Pending, NodeState::Pending),
        (StepStatus::Ready, NodeState::Ready),
        (StepStatus::Claimed, NodeState::Running),
        (StepStatus::Blocked, NodeState::Blocked),
        (StepStatus::Waiting, NodeState::Waiting),
        (StepStatus::Succeeded, NodeState::Succeeded),
        (StepStatus::Failed, NodeState::Failed),
        (StepStatus::Rejected, NodeState::Rejected),
        (StepStatus::Cancelled, NodeState::Cancelled),
    ];
    for (status, expected) in cases {
        let views = node_views(&graph, RunStatus::Running, &[step("context", status)]);
        let context = view(&views, "context");
        assert_eq!(context.state, expected, "step status {status:?}");
        assert_eq!(context.iteration, 0);
        assert_eq!(context.attempt_count, 1);
        assert_eq!(context.iterations.len(), 1);
        assert_eq!(context.iterations[0].status, status);
    }
}

#[test]
fn node_without_step_is_pending() {
    let graph = WorkflowGraph::default_graph();
    let views = node_views(&graph, RunStatus::Running, &[]);
    let keys: Vec<&str> = views.iter().map(|v| v.node_key.as_str()).collect();
    assert_eq!(keys, DEFAULT_KEYS);
    for node in &views {
        assert_eq!(node.state, NodeState::Pending, "{}", node.node_key);
        assert_eq!(node.iteration, 0, "{}", node.node_key);
        assert_eq!(node.attempt_count, 0, "{}", node.node_key);
        assert!(node.iterations.is_empty(), "{}", node.node_key);
        assert!(!node.is_active, "{}", node.node_key);
    }
    let join = view(&views, "join_dev_qa").join.clone();
    assert_eq!(
        join,
        Some(JoinView {
            required: 2,
            succeeded: 0
        })
    );
}

#[test]
fn active_node_priority() {
    let graph = WorkflowGraph::default_graph();

    let views = node_views(
        &graph,
        RunStatus::Running,
        &[
            step("context", StepStatus::Succeeded),
            step("analysis", StepStatus::Succeeded),
            step("developer", StepStatus::Claimed),
            step("qa", StepStatus::Claimed),
        ],
    );
    assert_eq!(active(&views), ["developer", "qa"]);

    let views = node_views(
        &graph,
        RunStatus::Running,
        &[
            step("context", StepStatus::Succeeded),
            step("analysis", StepStatus::Waiting),
            step("developer", StepStatus::Waiting),
            step("qa", StepStatus::Ready),
        ],
    );
    assert_eq!(active(&views), ["analysis"]);

    let views = node_views(
        &graph,
        RunStatus::Running,
        &[
            step("context", StepStatus::Succeeded),
            step("analysis", StepStatus::Succeeded),
            step("developer", StepStatus::Ready),
            step("qa", StepStatus::Ready),
        ],
    );
    assert_eq!(active(&views), ["developer"]);

    let views = node_views(
        &graph,
        RunStatus::Running,
        &[
            step("context", StepStatus::Succeeded),
            step("analysis", StepStatus::Succeeded),
            step("developer", StepStatus::Succeeded),
        ],
    );
    assert!(active(&views).is_empty());
}

#[test]
fn terminal_run_has_no_active_node() {
    let graph = WorkflowGraph::default_graph();
    let steps = [
        step("developer", StepStatus::Claimed),
        step("qa", StepStatus::Ready),
    ];
    // The same steps under a running run make `developer` active, so the terminal case is not vacuous.
    let running = node_views(&graph, RunStatus::Running, &steps);
    assert_eq!(active(&running), ["developer"]);
    for run in [
        RunStatus::Succeeded,
        RunStatus::Failed,
        RunStatus::Cancelled,
    ] {
        let views = node_views(&graph, run, &steps);
        assert!(active(&views).is_empty(), "run {run:?} has an active node");
    }
}
