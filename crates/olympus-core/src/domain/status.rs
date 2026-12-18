#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "approval_decision", rename_all = "snake_case")]
pub enum ApprovalDecision {
    Approved,
    Rejected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Running,
    Blocked,
    Cancelling,
    Cancelled,
    Succeeded,
    Failed,
}
const RUN_TRANSITIONS: &[(RunStatus, RunStatus)] = &[
    (RunStatus::Running, RunStatus::Blocked),
    (RunStatus::Running, RunStatus::Cancelling),
    (RunStatus::Running, RunStatus::Succeeded),
    (RunStatus::Running, RunStatus::Failed),
    (RunStatus::Blocked, RunStatus::Running),
    (RunStatus::Blocked, RunStatus::Cancelling),
    (RunStatus::Blocked, RunStatus::Failed),
    (RunStatus::Cancelling, RunStatus::Cancelled),
];
pub fn can_transition_run(from: RunStatus, to: RunStatus) -> bool {
    RUN_TRANSITIONS.contains(&(from, to))
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    Pending,
    Ready,
    Claimed,
    Blocked,
    Waiting,
    Succeeded,
    Failed,
    Rejected,
    Cancelled,
}
const STEP_TRANSITIONS: &[(StepStatus, StepStatus)] = &[
    (StepStatus::Pending, StepStatus::Ready),
    (StepStatus::Pending, StepStatus::Cancelled),
    (StepStatus::Ready, StepStatus::Claimed),
    (StepStatus::Ready, StepStatus::Blocked),
    (StepStatus::Ready, StepStatus::Cancelled),
    (StepStatus::Claimed, StepStatus::Succeeded),
    (StepStatus::Claimed, StepStatus::Failed),
    (StepStatus::Claimed, StepStatus::Rejected),
    (StepStatus::Claimed, StepStatus::Blocked),
    (StepStatus::Claimed, StepStatus::Waiting),
    (StepStatus::Claimed, StepStatus::Ready),
    (StepStatus::Claimed, StepStatus::Cancelled),
    (StepStatus::Waiting, StepStatus::Succeeded),
    (StepStatus::Waiting, StepStatus::Failed),
    (StepStatus::Waiting, StepStatus::Rejected),
    (StepStatus::Waiting, StepStatus::Ready),
    (StepStatus::Waiting, StepStatus::Cancelled),
    (StepStatus::Blocked, StepStatus::Ready),
    (StepStatus::Blocked, StepStatus::Cancelled),
];
pub fn can_transition_step(from: StepStatus, to: StepStatus) -> bool {
    STEP_TRANSITIONS.contains(&(from, to))
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttemptStatus {
    Started,
    Suspended,
    Succeeded,
    Failed,
    Abandoned,
    Cancelled,
}
const ATTEMPT_TRANSITIONS: &[(AttemptStatus, AttemptStatus)] = &[
    (AttemptStatus::Started, AttemptStatus::Suspended),
    (AttemptStatus::Started, AttemptStatus::Succeeded),
    (AttemptStatus::Started, AttemptStatus::Failed),
    (AttemptStatus::Started, AttemptStatus::Abandoned),
    (AttemptStatus::Started, AttemptStatus::Cancelled),
    (AttemptStatus::Suspended, AttemptStatus::Succeeded),
    (AttemptStatus::Suspended, AttemptStatus::Failed),
    (AttemptStatus::Suspended, AttemptStatus::Cancelled),
];
pub fn can_transition_attempt(from: AttemptStatus, to: AttemptStatus) -> bool {
    ATTEMPT_TRANSITIONS.contains(&(from, to))
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    Agent,
    Llm,
    Gate,
    Human,
    Wait,
    Join,
    Operation,
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_transition_table_is_closed() {
        use RunStatus::*;
        let states = [Running, Blocked, Cancelling, Cancelled, Succeeded, Failed];
        let allowed = [
            (Running, Blocked),
            (Running, Cancelling),
            (Running, Succeeded),
            (Running, Failed),
            (Blocked, Running),
            (Blocked, Cancelling),
            (Blocked, Failed),
            (Cancelling, Cancelled),
        ];
        for &from in &states {
            for &to in &states {
                assert_eq!(can_transition_run(from, to), allowed.contains(&(from, to)));
            }
        }
        use StepStatus as S;
        let states = [
            S::Pending,
            S::Ready,
            S::Claimed,
            S::Blocked,
            S::Waiting,
            S::Succeeded,
            S::Failed,
            S::Rejected,
            S::Cancelled,
        ];
        let allowed = [
            (S::Pending, S::Ready),
            (S::Pending, S::Cancelled),
            (S::Ready, S::Claimed),
            (S::Ready, S::Blocked),
            (S::Ready, S::Cancelled),
            (S::Claimed, S::Succeeded),
            (S::Claimed, S::Failed),
            (S::Claimed, S::Rejected),
            (S::Claimed, S::Blocked),
            (S::Claimed, S::Waiting),
            (S::Claimed, S::Ready),
            (S::Claimed, S::Cancelled),
            (S::Waiting, S::Succeeded),
            (S::Waiting, S::Failed),
            (S::Waiting, S::Rejected),
            (S::Waiting, S::Ready),
            (S::Waiting, S::Cancelled),
            (S::Blocked, S::Ready),
            (S::Blocked, S::Cancelled),
        ];
        for &from in &states {
            for &to in &states {
                assert_eq!(can_transition_step(from, to), allowed.contains(&(from, to)));
            }
        }
        use AttemptStatus as A;
        let states = [
            A::Started,
            A::Suspended,
            A::Succeeded,
            A::Failed,
            A::Abandoned,
            A::Cancelled,
        ];
        let allowed = [
            (A::Started, A::Suspended),
            (A::Started, A::Succeeded),
            (A::Started, A::Failed),
            (A::Started, A::Abandoned),
            (A::Started, A::Cancelled),
            (A::Suspended, A::Succeeded),
            (A::Suspended, A::Failed),
            (A::Suspended, A::Cancelled),
        ];
        for &from in &states {
            for &to in &states {
                assert_eq!(
                    can_transition_attempt(from, to),
                    allowed.contains(&(from, to))
                );
            }
        }
    }
}
