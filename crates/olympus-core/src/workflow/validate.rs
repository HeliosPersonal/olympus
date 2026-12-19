use super::graph::{EdgeKind, NodeKind, WorkflowGraph};
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GraphError {
    #[error("duplicate node key: {0}")]
    DuplicateNodeKey(String),
    #[error("invalid node key: {0}")]
    InvalidNodeKey(String),
    #[error("unknown node: {0}")]
    UnknownNode(String),
    #[error("unsupported schema version: {0}")]
    UnsupportedSchemaVersion(u16),
    #[error("cycle without rework edge: {0:?}")]
    CycleWithoutReworkEdge(Vec<String>),
    #[error("rework source is not a gate: {0}")]
    ReworkFromNonGate(String),
    #[error("rework target is not an agent: {0}")]
    ReworkToNonAgent(String),
    #[error("rework limit out of range at {from}: {value}")]
    ReworkLimitOutOfRange { from: String, value: u32 },
    #[error("rework target {to} is not an ancestor of {from}")]
    ReworkTargetNotAncestor { from: String, to: String },
    #[error("join needs two inputs: {0}")]
    JoinNeedsTwoInputs(String),
    #[error("no start node")]
    NoStartNode,
    #[error("unreachable node: {0}")]
    UnreachableNode(String),
    #[error("invalid wait config: {0}")]
    WaitConfigInvalid(String),
    #[error("invalid human config: {0}")]
    HumanConfigInvalid(String),
}

pub fn validate(graph: &WorkflowGraph) -> Result<(), Vec<GraphError>> {
    let mut errors = Vec::new();
    if graph.schema_version != 1 {
        errors.push(GraphError::UnsupportedSchemaVersion(graph.schema_version));
    }
    let mut nodes = HashMap::new();
    for node in &graph.nodes {
        let key = node.key.as_str();
        if key.is_empty()
            || key.len() > 63
            || !key.as_bytes()[0].is_ascii_lowercase()
            || !key
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
        {
            errors.push(GraphError::InvalidNodeKey(key.into()));
        }
        if nodes.insert(key, node.kind).is_some() {
            errors.push(GraphError::DuplicateNodeKey(key.into()));
        }
        let config = node.config.as_object();
        match node.kind {
            NodeKind::Human => {
                let valid = config.is_some_and(|c| {
                    c.keys().all(|k| k == "approval_scope")
                        && c.get("approval_scope")
                            .is_none_or(|v| matches!(v.as_str(), Some("production" | "rollback")))
                });
                if !valid {
                    errors.push(GraphError::HumanConfigInvalid(key.into()));
                }
            }
            NodeKind::Wait => {
                let valid = config.is_some_and(|c| {
                    if c.len() == 1 {
                        c.get("delay_ms")
                            .and_then(|v| v.as_i64())
                            .is_some_and(|n| (1_000..=86_400_000).contains(&n))
                    } else if c.len() == 2 {
                        c.get("timeout_ms")
                            .and_then(|v| v.as_i64())
                            .is_some_and(|n| (60_000..=86_400_000).contains(&n))
                            && c.get("correlation_id")
                                .and_then(|v| v.as_str())
                                .is_some_and(|id| {
                                    !id.is_empty()
                                        && id.len() <= 64
                                        && id.bytes().all(|b| {
                                            b.is_ascii_lowercase()
                                                || b.is_ascii_digit()
                                                || b"_.:-".contains(&b)
                                        })
                                })
                    } else {
                        false
                    }
                });
                if !valid {
                    errors.push(GraphError::WaitConfigInvalid(key.into()));
                }
            }
            _ => {}
        }
    }
    let mut incoming: HashMap<&str, usize> = nodes.keys().map(|&k| (k, 0)).collect();
    let mut adjacency: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut incoming_sources: HashMap<&str, HashSet<&str>> = HashMap::new();
    for edge in &graph.edges {
        for key in [&edge.from, &edge.to] {
            if !nodes.contains_key(key.as_str()) {
                errors.push(GraphError::UnknownNode(key.clone()));
            }
        }
        if edge.kind == EdgeKind::Next
            && nodes.contains_key(edge.from.as_str())
            && nodes.contains_key(edge.to.as_str())
        {
            *incoming
                .get_mut(edge.to.as_str())
                .expect("known edge target") += 1;
            adjacency.entry(&edge.from).or_default().push(&edge.to);
            incoming_sources
                .entry(&edge.to)
                .or_default()
                .insert(&edge.from);
        }
    }
    let starts: Vec<_> = incoming
        .iter()
        .filter_map(|(&k, &v)| (v == 0).then_some(k))
        .collect();
    if starts.is_empty() {
        errors.push(GraphError::NoStartNode);
    }
    let reachable = |start: &str, target: &str| {
        let mut seen = HashSet::new();
        let mut queue = vec![start];
        while let Some(k) = queue.pop() {
            if !seen.insert(k) {
                continue;
            }
            if k == target {
                return true;
            }
            if let Some(next) = adjacency.get(k) {
                queue.extend(next.iter().copied());
            }
        }
        false
    };
    for node in &graph.nodes {
        if node.kind == NodeKind::Join
            && incoming_sources
                .get(node.key.as_str())
                .map_or(0, HashSet::len)
                < 2
        {
            errors.push(GraphError::JoinNeedsTwoInputs(node.key.clone()));
        }
        if !starts.iter().any(|s| reachable(s, &node.key)) {
            errors.push(GraphError::UnreachableNode(node.key.clone()));
        }
    }
    let mut queue: VecDeque<_> = starts.into_iter().collect();
    while let Some(key) = queue.pop_front() {
        if let Some(next) = adjacency.get(key) {
            for dest in next {
                let count = incoming.get_mut(dest).expect("known edge target");
                *count -= 1;
                if *count == 0 {
                    queue.push_back(dest);
                }
            }
        }
    }
    let mut cyclic: Vec<String> = incoming
        .into_iter()
        .filter_map(|(k, v)| (v > 0).then_some(k.to_owned()))
        .collect();
    cyclic.sort();
    if !cyclic.is_empty() {
        errors.push(GraphError::CycleWithoutReworkEdge(cyclic));
    }
    for edge in graph.edges.iter().filter(|e| e.kind == EdgeKind::Rework) {
        if let Some(kind) = nodes.get(edge.from.as_str())
            && *kind != NodeKind::Gate
        {
            errors.push(GraphError::ReworkFromNonGate(edge.from.clone()));
        }
        if let Some(kind) = nodes.get(edge.to.as_str())
            && *kind != NodeKind::Agent
        {
            errors.push(GraphError::ReworkToNonAgent(edge.to.clone()));
        }
        let value = edge.max_iterations.unwrap_or(0);
        if !(1..=10).contains(&value) {
            errors.push(GraphError::ReworkLimitOutOfRange {
                from: edge.from.clone(),
                value,
            });
        }
        if nodes.contains_key(edge.from.as_str())
            && nodes.contains_key(edge.to.as_str())
            && (edge.from == edge.to || !reachable(&edge.to, &edge.from))
        {
            errors.push(GraphError::ReworkTargetNotAncestor {
                from: edge.from.clone(),
                to: edge.to.clone(),
            });
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}
