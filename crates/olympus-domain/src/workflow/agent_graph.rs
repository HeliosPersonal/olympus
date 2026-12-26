//! The graph of the agent delivery workflow: two routing gates and a CI gate in one chain,
//! because a gate has one rework edge. After the CI gate the verified commit is merged and its
//! candidate is built.

use serde_json::{Value, json};

use super::graph::{EdgeKind, GraphEdge, GraphNode, NodeKind, WorkflowGraph};

/// How often each rework edge may send the run back.
const REWORK_LIMIT: u32 = 3;

pub fn agent_delivery_graph() -> WorkflowGraph {
    use NodeKind::{Agent, Gate, Human, Join, Operation};
    let operation = |name: &str| json!({"operation": name});
    let nodes = vec![
        node("context", Agent, Some("explorer"), json!({})),
        node("analysis", Agent, Some("analyst"), json!({})),
        node("developer", Agent, Some("developer"), json!({})),
        node("qa", Agent, Some("qa"), json!({})),
        node("join_dev_qa", Join, None, json!({})),
        node(
            "paired_verify",
            Operation,
            None,
            operation("paired_verification"),
        ),
        node("oracle_review", Agent, Some("oracle"), json!({})),
        node("gate_implementation", Gate, None, json!({})),
        node("gate_tests", Gate, None, json!({})),
        node("ci", Operation, None, operation("ci")),
        node("ci_gate", Gate, None, json!({})),
        node("merge", Operation, None, operation("merge")),
        node("candidate", Operation, None, operation("candidate_build")),
        node(
            "approval",
            Human,
            None,
            json!({"approval_scope": "production"}),
        ),
        node("deploy", Operation, None, operation("deploy")),
    ];
    let next = [
        ("context", "analysis"),
        ("analysis", "developer"),
        ("analysis", "qa"),
        ("developer", "join_dev_qa"),
        ("qa", "join_dev_qa"),
        ("join_dev_qa", "paired_verify"),
        ("paired_verify", "oracle_review"),
        ("oracle_review", "gate_implementation"),
        ("gate_implementation", "gate_tests"),
        ("gate_tests", "ci"),
        ("ci", "ci_gate"),
        ("ci_gate", "merge"),
        ("merge", "candidate"),
        ("candidate", "approval"),
        ("approval", "deploy"),
    ];
    let rework = [
        ("gate_implementation", "developer"),
        ("gate_tests", "qa"),
        ("ci_gate", "developer"),
    ];
    let edges = next
        .into_iter()
        .map(|(from, to)| edge(from, to, EdgeKind::Next, None))
        .chain(
            rework
                .into_iter()
                .map(|(from, to)| edge(from, to, EdgeKind::Rework, Some(REWORK_LIMIT))),
        )
        .collect();
    WorkflowGraph {
        schema_version: 1,
        nodes,
        edges,
    }
}

fn node(key: &str, kind: NodeKind, role: Option<&str>, config: Value) -> GraphNode {
    GraphNode {
        key: key.into(),
        kind,
        title: key.into(),
        role: role.map(str::to_owned),
        config,
    }
}

fn edge(from: &str, to: &str, kind: EdgeKind, max_iterations: Option<u32>) -> GraphEdge {
    GraphEdge {
        from: from.into(),
        to: to.into(),
        kind,
        max_iterations,
    }
}
