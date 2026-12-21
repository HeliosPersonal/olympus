use olympus_core::{
    clock::{Clock, SharedClock},
    domain::{
        actor::Actor,
        status::{ApprovalDecision, AttemptStatus, NodeKind, RunStatus, StepStatus},
    },
    ids::{
        ArtifactId, AttemptId, MemberId, ProjectId, RunId, SignalId, StepId, TaskId,
        WorkflowRevisionId,
    },
};

#[test]
fn existing_core_paths_expose_domain_types() {
    let _: Option<ProjectId> = None;
    let _: Option<TaskId> = None;
    let _: Option<WorkflowRevisionId> = None;
    let _: Option<RunId> = None;
    let _: Option<StepId> = None;
    let _: Option<AttemptId> = None;
    let _: Option<ArtifactId> = None;
    let _: Option<MemberId> = None;
    let _: Option<SignalId> = None;
    let _: Option<Actor> = None;
    let _: Option<ApprovalDecision> = None;
    let _: Option<RunStatus> = None;
    let _: Option<StepStatus> = None;
    let _: Option<AttemptStatus> = None;
    let _: Option<NodeKind> = None;
    fn accepts_clock(_: Option<SharedClock>) {}
    fn clock_object_safe(_: &dyn Clock) {}
    accepts_clock(None);
    let _ = clock_object_safe;
}
