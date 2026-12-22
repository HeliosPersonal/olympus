use olympus_domain::{
    workflow::graph::EdgeKind, workflow::graph::GraphEdge, workflow::graph::NodeKind,
    workflow::graph::WorkflowGraph, workflow::validate::GraphError, workflow::validate::validate,
};

fn rework(graph: &mut WorkflowGraph) -> &mut GraphEdge {
    graph
        .edges
        .iter_mut()
        .find(|e| e.kind == EdgeKind::Rework)
        .expect("default graph has a rework edge")
}

#[test]
fn node_kind_enum_is_closed() {
    let kinds = [
        NodeKind::Agent,
        NodeKind::Llm,
        NodeKind::Gate,
        NodeKind::Human,
        NodeKind::Wait,
        NodeKind::Join,
        NodeKind::Operation,
    ];
    let mut names: Vec<_> = kinds
        .iter()
        .map(|kind| serde_json::to_value(kind).unwrap())
        .collect();
    names.sort_by_key(|v| v.to_string());
    assert_eq!(
        names,
        ["agent", "gate", "human", "join", "llm", "operation", "wait"].map(serde_json::Value::from)
    );
}

#[test]
fn validate_rejects_unknown_kind_in_json() {
    let mut graph = serde_json::to_value(WorkflowGraph::default_graph()).unwrap();
    graph["nodes"][0]["kind"] = "script".into();
    assert!(serde_json::from_value::<WorkflowGraph>(graph).is_err());
}

#[test]
fn default_graph_validates() {
    assert!(validate(&WorkflowGraph::default_graph()).is_ok());
}

#[test]
fn validate_rejects_rework_from_non_gate() {
    let mut graph = WorkflowGraph::default_graph();
    rework(&mut graph).from = "oracle_review".into();
    assert!(
        matches!(validate(&graph), Err(errors) if errors.iter().any(|e| matches!(e, GraphError::ReworkFromNonGate(k) if k == "oracle_review")))
    );
}

#[test]
fn validate_rejects_rework_to_non_agent() {
    let mut graph = WorkflowGraph::default_graph();
    rework(&mut graph).to = "join_dev_qa".into();
    assert!(
        matches!(validate(&graph), Err(errors) if errors.iter().any(|e| matches!(e, GraphError::ReworkToNonAgent(k) if k == "join_dev_qa")))
    );
}

#[test]
fn validate_rejects_rework_limit_out_of_range() {
    for value in [0, 11] {
        let mut graph = WorkflowGraph::default_graph();
        rework(&mut graph).max_iterations = Some(value);
        assert!(
            matches!(validate(&graph), Err(errors) if errors.iter().any(|e| matches!(e, GraphError::ReworkLimitOutOfRange { from, value: v } if from == "oracle_gate" && *v == value)))
        );
    }
}

#[test]
fn validate_rejects_cycle_without_rework_edge() {
    let mut graph = WorkflowGraph::default_graph();
    graph.edges.push(GraphEdge {
        from: "oracle_gate".into(),
        to: "developer".into(),
        kind: EdgeKind::Next,
        max_iterations: None,
    });
    assert!(
        matches!(validate(&graph), Err(errors) if errors.iter().any(|e| matches!(e, GraphError::CycleWithoutReworkEdge(_))))
    );
}

#[test]
fn validate_rejects_duplicate_and_invalid_keys() {
    let mut graph = WorkflowGraph::default_graph();
    graph.nodes[1].key = graph.nodes[0].key.clone();
    assert!(
        matches!(validate(&graph), Err(errors) if errors.iter().any(|e| matches!(e, GraphError::DuplicateNodeKey(k) if k == "context")))
    );
    for key in ["", "Upper", "has-dash", &"a".repeat(64)] {
        let mut graph = WorkflowGraph::default_graph();
        graph.nodes[0].key = key.into();
        assert!(validate(&graph).is_err(), "invalid key {key:?}");
    }
}

#[test]
fn validate_rejects_rework_target_that_is_not_ancestor() {
    let mut graph = WorkflowGraph::default_graph();
    rework(&mut graph).to = "deploy".into();
    // Use an agent outside the gate's ancestry.
    graph
        .nodes
        .iter_mut()
        .find(|n| n.key == "deploy")
        .unwrap()
        .kind = NodeKind::Agent;
    assert!(
        matches!(validate(&graph), Err(errors) if errors.iter().any(|e| matches!(e, GraphError::ReworkTargetNotAncestor { from, to } if from == "oracle_gate" && to == "deploy")))
    );
}

#[test]
fn validate_rejects_join_with_one_input() {
    let mut graph = WorkflowGraph::default_graph();
    graph
        .edges
        .retain(|e| !(e.from == "qa" && e.to == "join_dev_qa"));
    assert!(
        matches!(validate(&graph), Err(errors) if errors.iter().any(|e| matches!(e, GraphError::JoinNeedsTwoInputs(k) if k == "join_dev_qa")))
    );
}

#[test]
fn validate_rejects_graph_without_start_and_unreachable_cycle() {
    let mut graph = WorkflowGraph::default_graph();
    graph.edges.push(GraphEdge {
        from: "deploy".into(),
        to: "context".into(),
        kind: EdgeKind::Next,
        max_iterations: None,
    });
    assert!(
        matches!(validate(&graph), Err(errors) if errors.iter().any(|e| matches!(e, GraphError::NoStartNode)))
    );
    let mut graph = WorkflowGraph::default_graph();
    graph.edges.retain(|e| e.to != "developer");
    graph.edges.push(GraphEdge {
        from: "developer".into(),
        to: "developer".into(),
        kind: EdgeKind::Next,
        max_iterations: None,
    });
    assert!(
        matches!(validate(&graph), Err(errors) if errors.iter().any(|e| matches!(e, GraphError::UnreachableNode(k) if k == "developer")))
    );
}

#[test]
fn validate_requires_object_config_for_wait_and_human() {
    for (kind, expected_human) in [(NodeKind::Human, true), (NodeKind::Wait, false)] {
        let mut graph = WorkflowGraph::default_graph();
        let node = graph
            .nodes
            .iter_mut()
            .find(|n| n.key == "approval")
            .unwrap();
        node.kind = kind;
        node.config = serde_json::json!([]);
        assert!(
            matches!(validate(&graph), Err(errors) if errors.iter().any(|e| if expected_human { matches!(e, GraphError::HumanConfigInvalid(k) if k == "approval") } else { matches!(e, GraphError::WaitConfigInvalid(k) if k == "approval") }))
        );
    }
}

#[test]
fn validate_rejects_join_with_duplicate_edges_from_one_source() {
    let mut graph = WorkflowGraph::default_graph();
    graph
        .edges
        .retain(|e| !(e.from == "qa" && e.to == "join_dev_qa"));
    graph.edges.push(GraphEdge {
        from: "developer".into(),
        to: "join_dev_qa".into(),
        kind: EdgeKind::Next,
        max_iterations: None,
    });
    assert!(
        matches!(validate(&graph), Err(errors) if errors.iter().any(|e| matches!(e, GraphError::JoinNeedsTwoInputs(k) if k == "join_dev_qa")))
    );
}

#[test]
fn validate_wait_and_human_config() {
    use serde_json::json;
    for config in [
        json!({"delay_ms": 999}),
        json!({"timeout_ms": 59999, "correlation_id": "ci"}),
        json!({"delay_ms": 1000, "timeout_ms": 60000, "correlation_id": "ci"}),
    ] {
        let mut graph = WorkflowGraph::default_graph();
        let node = graph
            .nodes
            .iter_mut()
            .find(|node| node.key == "approval")
            .unwrap();
        node.kind = NodeKind::Wait;
        node.config = config;
        assert!(
            matches!(validate(&graph), Err(errors) if errors.iter().any(|e| matches!(e, GraphError::WaitConfigInvalid(_))))
        );
    }
    let mut graph = WorkflowGraph::default_graph();
    graph
        .nodes
        .iter_mut()
        .find(|node| node.key == "approval")
        .unwrap()
        .config = json!({"unexpected": true});
    assert!(
        matches!(validate(&graph), Err(errors) if errors.iter().any(|e| matches!(e, GraphError::HumanConfigInvalid(_))))
    );
}
