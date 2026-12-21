use olympus_domain::{domain::status::*, ids::*};
use uuid::Uuid;

#[test]
fn all_ids_round_trip_uuid_and_preserve_wire_formats() {
    let id = Uuid::parse_str("018f1f20-7b6a-7cc0-8c20-123456789abc").unwrap();
    macro_rules! check { ($($t:ty),*) => { $(let v = <$t>::from_uuid(id); assert_eq!(v.as_uuid(), id); assert_eq!(v.to_string(), id.to_string()); assert_eq!(v.to_string().parse::<$t>().unwrap(), v); assert_eq!(serde_json::to_string(&v).unwrap(), format!("\"{}\"", id));)* } }
    check!(
        ProjectId,
        TaskId,
        WorkflowRevisionId,
        RunId,
        StepId,
        AttemptId,
        ArtifactId,
        MemberId,
        SignalId
    );
}

#[test]
fn database_strings_round_trip_all_variants() {
    macro_rules! check { ($t:ty, $($v:ident => $s:literal),+ $(,)?) => { $(assert_eq!(<$t>::$v.as_db_str(), $s); assert_eq!(<$t>::$v.as_db_str().parse::<$t>().unwrap(), <$t>::$v);)+ } }
    check!(ApprovalDecision, Approved => "approved", Rejected => "rejected");
    check!(RunStatus, Running => "running", Blocked => "blocked", Cancelling => "cancelling", Cancelled => "cancelled", Succeeded => "succeeded", Failed => "failed");
    check!(StepStatus, Pending => "pending", Ready => "ready", Claimed => "claimed", Blocked => "blocked", Waiting => "waiting", Succeeded => "succeeded", Failed => "failed", Rejected => "rejected", Cancelled => "cancelled");
    check!(AttemptStatus, Started => "started", Suspended => "suspended", Succeeded => "succeeded", Failed => "failed", Abandoned => "abandoned", Cancelled => "cancelled");
    check!(NodeKind, Agent => "agent", Llm => "llm", Gate => "gate", Human => "human", Wait => "wait", Join => "join", Operation => "operation");
}

#[test]
fn database_strings_reject_invalid_values() {
    macro_rules! check {
        ($t:ty, $wrong:literal) => {
            assert!("".parse::<$t>().is_err());
            assert!("not_a_variant".parse::<$t>().is_err());
            assert!($wrong.parse::<$t>().is_err());
        };
    }
    check!(ApprovalDecision, "APPROVED");
    check!(RunStatus, "RUNNING");
    check!(StepStatus, "PENDING");
    check!(AttemptStatus, "STARTED");
    check!(NodeKind, "AGENT");
}
