//! constant-learning-poc T5, AC-05: the pure rules of a production approval.

use chrono::{DateTime, Duration, Utc};
use olympus_domain::{
    ids::{ProjectId, RunId},
    release::approval::{
        APPROVAL_TTL_SECS, ClaimDecision, ClaimDenial, ClaimFacts, ClaimInput, approval_page_path,
        check_claim,
    },
    workflow::operations::OperationState,
};
use uuid::Uuid;

fn now() -> DateTime<Utc> {
    "2026-12-25T10:00:00Z".parse().expect("timestamp")
}

#[test]
fn claim_check_order() {
    assert_eq!(APPROVAL_TTL_SECS, 1800);
    let input = ClaimInput {
        target: "constant-learning-production",
        image_digest: "sha256:1",
        source_sha: "a",
        live_digest: Some("sha256:live"),
        run_id: "100",
        run_attempt: 1,
    };
    // Every check fails; each step repairs the one that answered.
    let mut facts = ClaimFacts {
        target: "other",
        image_digest: "sha256:2",
        source_sha: "b",
        revoked: true,
        run_cancelled: true,
        consumed_by: Some(("101", 1)),
        operation: OperationState::Confirmed,
        expires_at: now() - Duration::seconds(1),
        candidate_current: false,
        target_revision: Some("sha256:old"),
    };
    let denied = |facts: &ClaimFacts<'_>, expected: ClaimDenial| {
        assert_eq!(check_claim(facts, &input, now()), Err(expected));
    };
    denied(&facts, ClaimDenial::TargetMismatch);
    facts.target = input.target;
    denied(&facts, ClaimDenial::DigestMismatch);
    facts.image_digest = input.image_digest;
    denied(&facts, ClaimDenial::SourceMismatch);
    facts.source_sha = input.source_sha;
    denied(&facts, ClaimDenial::Revoked);
    facts.revoked = false;
    denied(&facts, ClaimDenial::Revoked);
    facts.run_cancelled = false;
    denied(&facts, ClaimDenial::Consumed);
    facts.consumed_by = Some(("100", 2));
    denied(&facts, ClaimDenial::Consumed);
    // The same run and attempt is answered before any later check.
    facts.consumed_by = Some(("100", 1));
    assert_eq!(
        check_claim(&facts, &input, now()),
        Ok(ClaimDecision::AlreadyClaimed)
    );
    facts.consumed_by = None;
    denied(&facts, ClaimDenial::Consumed);
    facts.operation = OperationState::Failed;
    denied(&facts, ClaimDenial::Consumed);
    facts.operation = OperationState::Reserved;
    denied(&facts, ClaimDenial::Expired);
    facts.expires_at = now();
    denied(&facts, ClaimDenial::Superseded);
    facts.candidate_current = true;
    denied(&facts, ClaimDenial::TargetRevisionStale);
    facts.target_revision = input.live_digest;
    assert_eq!(check_claim(&facts, &input, now()), Ok(ClaimDecision::Claim));
    facts.target_revision = None;
    assert_eq!(check_claim(&facts, &input, now()), Ok(ClaimDecision::Claim));
}

#[test]
fn approval_page_path_is_stable() {
    let id = |n: u128| Uuid::from_u128(n);
    assert_eq!(
        approval_page_path(ProjectId(id(1)), RunId(id(2)), "approval"),
        "/#approval/00000000-0000-0000-0000-000000000001/00000000-0000-0000-0000-000000000002/approval"
    );
}
