pub use crate::domain::status::NodeKind;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowGraph {
    pub schema_version: u16,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GraphNode {
    pub key: String,
    pub kind: NodeKind,
    pub title: String,
    pub role: Option<String>,
    pub config: serde_json::Value,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphEdge {
    pub from: String,
    pub to: String,
    pub kind: EdgeKind,
    pub max_iterations: Option<u32>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeKind {
    Next,
    Rework,
}
impl WorkflowGraph {
    pub fn default_graph() -> Self {
        let specs = [
            ("context", NodeKind::Agent, Some("explorer")),
            ("analysis", NodeKind::Agent, Some("analyst")),
            ("developer", NodeKind::Agent, Some("developer")),
            ("qa", NodeKind::Agent, Some("qa")),
            ("join_dev_qa", NodeKind::Join, None),
            ("oracle_review", NodeKind::Agent, Some("oracle")),
            ("oracle_gate", NodeKind::Gate, None),
            ("ci", NodeKind::Operation, None),
            ("approval", NodeKind::Human, None),
            ("deploy", NodeKind::Operation, None),
        ];
        let nodes = specs
            .into_iter()
            .map(|(key, kind, role)| GraphNode {
                key: key.into(),
                kind,
                title: key.into(),
                role: role.map(str::to_owned),
                config: match key {
                    "ci" => serde_json::json!({"operation":"ci"}),
                    "approval" => serde_json::json!({"approval_scope":"production"}),
                    "deploy" => serde_json::json!({"operation":"deploy"}),
                    _ => serde_json::json!({}),
                },
            })
            .collect();
        let pairs = [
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
        let mut edges: Vec<_> = pairs
            .into_iter()
            .map(|(from, to)| GraphEdge {
                from: from.into(),
                to: to.into(),
                kind: EdgeKind::Next,
                max_iterations: None,
            })
            .collect();
        edges.push(GraphEdge {
            from: "oracle_gate".into(),
            to: "developer".into(),
            kind: EdgeKind::Rework,
            max_iterations: Some(3),
        });
        Self {
            schema_version: 1,
            nodes,
            edges,
        }
    }
    pub fn initial_ready_nodes(&self) -> Vec<&GraphNode> {
        self.nodes
            .iter()
            .filter(|n| {
                !self
                    .edges
                    .iter()
                    .any(|e| e.kind == EdgeKind::Next && e.to == n.key)
            })
            .collect()
    }
    pub fn sha256(&self) -> [u8; 32] {
        Sha256::digest(serde_json::to_vec(self).expect("graph serializes")).into()
    }
}
