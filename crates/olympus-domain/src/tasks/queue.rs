//! Where a queued task goes in the manual order.

use crate::ids::TaskId;

const STEP: i64 = 1000;

/// The position of the moving task and, when no integer fit, new positions of the others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub position: i64,
    pub renumbered: Vec<(TaskId, i64)>,
}

/// `positioned` holds every task of the project that has a position, ordered by it. Without
/// `before` the task goes to the end. `None` when `before` is not another positioned task.
pub fn place(
    positioned: &[(TaskId, i64)],
    moving: TaskId,
    before: Option<TaskId>,
) -> Option<Placement> {
    let at = |position| Placement {
        position,
        renumbered: Vec::new(),
    };
    let Some(before) = before else {
        return Some(at(positioned.last().map_or(0, |last| last.1) + STEP));
    };
    let others: Vec<(TaskId, i64)> = positioned
        .iter()
        .copied()
        .filter(|(task, _)| *task != moving)
        .collect();
    let index = others.iter().position(|(task, _)| *task == before)?;
    let previous = index.checked_sub(1).map_or(0, |index| others[index].1);
    let next = others[index].1;
    if next - previous >= 2 {
        return Some(at(previous + (next - previous) / 2));
    }
    let mut order: Vec<TaskId> = others.into_iter().map(|(task, _)| task).collect();
    order.insert(index, moving);
    let mut renumbered: Vec<(TaskId, i64)> =
        order.into_iter().zip((1..).map(|n| n * STEP)).collect();
    let (_, position) = renumbered.remove(index);
    Some(Placement {
        position,
        renumbered,
    })
}
