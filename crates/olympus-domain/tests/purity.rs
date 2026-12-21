use chrono::{DateTime, Utc};
use olympus_domain::{
    clock::Clock,
    domain::actor::Actor,
    domain::status::{ApprovalDecision, RunStatus},
};

struct FixedClock(DateTime<Utc>);
impl Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        self.0
    }
}

#[test]
fn domain_public_api_accepts_deterministic_clock() {
    let instant = DateTime::parse_from_rfc3339("2024-01-02T03:04:05Z")
        .unwrap()
        .with_timezone(&Utc);
    assert_eq!(FixedClock(instant).now(), instant);
    let _ = (RunStatus::Running, ApprovalDecision::Approved);
}

#[test]
fn actor_types_are_available_from_domain() {
    let actor = Actor::System;
    assert_eq!(actor.as_history_string(), "system");
}
