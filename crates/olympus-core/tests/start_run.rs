use olympus_core::workflow::graph::WorkflowGraph;
use serde_json::json;

#[test]
fn default_graph_shape() {
    let graph = WorkflowGraph::default_graph();
    let value = serde_json::to_value(&graph).unwrap();
    let nodes = value["nodes"].as_array().unwrap();
    let expected = [
        ("context", "agent", Some("explorer")),
        ("analysis", "agent", Some("analyst")),
        ("developer", "agent", Some("developer")),
        ("qa", "agent", Some("qa")),
        ("join_dev_qa", "join", None),
        ("oracle_review", "agent", Some("oracle")),
        ("oracle_gate", "gate", None),
        ("ci", "operation", None),
        ("approval", "human", None),
        ("deploy", "operation", None),
    ];
    assert_eq!(value["schema_version"], 1);
    assert_eq!(nodes.len(), expected.len());
    for (node, (key, kind, role)) in nodes.iter().zip(expected) {
        assert_eq!(node["key"], key);
        assert_eq!(node["kind"], kind);
        assert_eq!(node["role"], json!(role));
        let config = match key {
            "ci" => json!({"operation":"ci"}),
            "approval" => json!({"approval_scope":"production"}),
            "deploy" => json!({"operation":"deploy"}),
            _ => json!({}),
        };
        assert_eq!(node["config"], config);
    }
    let edges = value["edges"].as_array().unwrap();
    let expected_edges = [
        ("context", "analysis"),
        ("analysis", "developer"),
        ("analysis", "qa"),
        ("developer", "join_dev_qa"),
        ("qa", "join_dev_qa"),
        ("join_dev_qa", "oracle_review"),
        ("oracle_review", "oracle_gate"),
        ("oracle_gate", "ci"),
        ("ci", "approval"),
        ("approval", "deploy"),
    ];
    assert_eq!(edges.len(), 11);
    for (edge, (from, to)) in edges.iter().zip(expected_edges) {
        assert_eq!(edge["from"], from);
        assert_eq!(edge["to"], to);
        assert_eq!(edge["kind"], "next");
        assert!(edge["max_iterations"].is_null());
    }
    assert_eq!(
        edges[10],
        json!({"from":"oracle_gate","to":"developer","kind":"rework","max_iterations":3})
    );
    assert_eq!(
        graph
            .initial_ready_nodes()
            .iter()
            .map(|n| n.key.as_str())
            .collect::<Vec<_>>(),
        vec!["context"]
    );
}
