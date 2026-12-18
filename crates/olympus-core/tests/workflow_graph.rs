use olympus_core::workflow::{
    graph::{EdgeKind, GraphEdge, NodeKind, WorkflowGraph},
    validate::{validate, GraphError},
};

fn rework(graph: &mut WorkflowGraph) -> &mut GraphEdge {
    graph
        .edges
        .iter_mut()
        .find(|e| e.kind == EdgeKind::Rework)
        .unwrap()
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
