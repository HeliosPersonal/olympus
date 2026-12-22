use super::{
    graph::{EdgeKind, WorkflowGraph},
    step_result::StepResult,
};
use crate::{
    domain::status::{NodeKind, RunStatus, StepStatus},
    ids::StepId,
};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvalidStepResult {
    GateRequiresVerdict,
    VerdictRequiresGate,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunAction {
    Noop,
    Continue,
    Fail,
    BlockLimit,
    BlockRejected,
}

pub fn mapped_step_status(
    kind: NodeKind,
    result: &StepResult,
    rework_iteration: Option<(i32, i32)>,
) -> Result<StepStatus, InvalidStepResult> {
    match result {
        StepResult::Succeeded if kind == NodeKind::Gate => {
            Err(InvalidStepResult::GateRequiresVerdict)
        }
        StepResult::GatePassed | StepResult::GateFailed { .. } if kind != NodeKind::Gate => {
            Err(InvalidStepResult::VerdictRequiresGate)
        }
        StepResult::Succeeded | StepResult::GatePassed => Ok(StepStatus::Succeeded),
        StepResult::Failed { .. } => Ok(StepStatus::Failed),
        StepResult::Rejected { .. } => Ok(StepStatus::Rejected),
        StepResult::GateFailed { .. } => Ok(
            if rework_iteration.is_some_and(|(iteration, limit)| iteration >= limit) {
                StepStatus::Blocked
            } else {
                StepStatus::Rejected
            },
        ),
    }
}
pub fn run_action(
    run_status: RunStatus,
    mapped: StepStatus,
    result: &StepResult,
    has_rework: bool,
) -> RunAction {
    if run_status != RunStatus::Running {
        return RunAction::Noop;
    }
    if mapped == StepStatus::Failed {
        RunAction::Fail
    } else if mapped == StepStatus::Blocked {
        RunAction::BlockLimit
    } else if (mapped == StepStatus::Rejected && !matches!(result, StepResult::GateFailed { .. }))
        || (matches!(result, StepResult::GateFailed { .. }) && !has_rework)
    {
        RunAction::BlockRejected
    } else {
        RunAction::Continue
    }
}
pub fn rework_nodes(graph: &WorkflowGraph, from: &str, to: &str) -> Vec<String> {
    let mut forward = HashSet::from([to.to_owned()]);
    let mut backward = HashSet::from([from.to_owned()]);
    loop {
        let before = forward.len();
        for e in graph.edges.iter().filter(|e| e.kind == EdgeKind::Next) {
            if forward.contains(&e.from) {
                forward.insert(e.to.clone());
            }
        }
        if before == forward.len() {
            break;
        }
    }
    loop {
        let before = backward.len();
        for e in graph.edges.iter().filter(|e| e.kind == EdgeKind::Next) {
            if backward.contains(&e.to) {
                backward.insert(e.from.clone());
            }
        }
        if before == backward.len() {
            break;
        }
    }
    graph
        .nodes
        .iter()
        .filter(|n| forward.contains(&n.key) && backward.contains(&n.key))
        .map(|n| n.key.clone())
        .collect()
}
pub fn ready_nodes(
    graph: &WorkflowGraph,
    from: &str,
    latest: &HashMap<String, (StepId, String)>,
) -> Vec<StepId> {
    graph
        .edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Next && e.from == from)
        .filter_map(|edge| {
            let (id, status) = latest.get(&edge.to)?;
            (status == "pending"
                && graph
                    .edges
                    .iter()
                    .filter(|e| e.kind == EdgeKind::Next && e.to == edge.to)
                    .all(|e| latest.get(&e.from).is_some_and(|(_, s)| s == "succeeded")))
            .then_some(*id)
        })
        .collect()
}
pub fn all_succeeded(latest: &HashMap<String, (StepId, String)>) -> bool {
    latest.values().all(|(_, s)| s == "succeeded")
}
