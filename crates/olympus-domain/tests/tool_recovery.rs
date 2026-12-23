//! The pure rules that decide what an uncertain external write did (AC-06, T6): the reason a
//! key is blocked, the revision reserved before a write and the judgement of an observation.

use chrono::{DateTime, TimeDelta, Utc};
use olympus_domain::tools::{
    ABANDONED_AFTER, BlockReason, Judgement, MAX_SENDS, Observed, ObservedPull, Operation,
    SETTLE_AFTER, expected_revision, judge,
};

const HEAD: &str = "1111111111111111111111111111111111111111";
const EARLIER: &str = "2222222222222222222222222222222222222222";
const FOREIGN: &str = "3333333333333333333333333333333333333333";

fn at(text: &str) -> DateTime<Utc> {
    text.parse().expect("test instant")
}

fn push() -> Operation {
    Operation::GitPush {
        head_sha: HEAD.to_owned(),
    }
}

fn pr_open() -> Operation {
    Operation::PrOpen {
        base: "main".to_owned(),
        title: "Add the widget".to_owned(),
        body: "It works.".to_owned(),
    }
}

fn pr_update(title: Option<&str>, body: Option<&str>) -> Operation {
    Operation::PrUpdate {
        number: 7,
        title: title.map(str::to_owned),
        body: body.map(str::to_owned),
    }
}

fn ci() -> Operation {
    Operation::CiStart {
        workflow: "ci.yml".to_owned(),
        head_sha: HEAD.to_owned(),
    }
}

fn pull(base: &str, title: &str, body: &str, updated: &str) -> Observed {
    Observed::Pull(Some(ObservedPull {
        base_ref: base.to_owned(),
        title: title.to_owned(),
        body: body.to_owned(),
        updated_at: at(updated),
    }))
}

fn same_pull() -> Observed {
    pull(
        "main",
        "Add the widget",
        "It works.",
        "2026-12-14T10:00:00Z",
    )
}

fn branch(sha: &str) -> Observed {
    Observed::Branch(Some(sha.to_owned()))
}

#[test]
fn expected_revision_table() {
    let updated = "2026-12-14T10:00:00.123456Z";
    let cases: [(Operation, Observed, &str); 14] = [
        (push(), branch(EARLIER), EARLIER),
        (push(), Observed::Branch(None), "absent"),
        (pr_open(), Observed::Pull(None), "no-pull-request"),
        (pr_open(), same_pull(), "no-pull-request"),
        (
            pr_update(Some("t"), None),
            pull("main", "a", "b", updated),
            "2026-12-14T10:00:00.123456Z",
        ),
        (
            pr_update(None, Some("b")),
            pull("main", "a", "b", "2026-12-14T10:00:00Z"),
            "2026-12-14T10:00:00.000000Z",
        ),
        (ci(), Observed::Run(None), HEAD),
        (ci(), Observed::Run(Some(1001)), HEAD),
        // Observations that do not fit the operation.
        (push(), Observed::Run(None), ""),
        (push(), Observed::Pull(None), ""),
        (pr_open(), Observed::Branch(None), ""),
        (pr_update(Some("t"), None), Observed::Pull(None), ""),
        (pr_update(Some("t"), None), Observed::Run(None), ""),
        (ci(), Observed::Branch(None), ""),
    ];
    for (operation, observed, expected) in cases {
        assert_eq!(
            expected_revision(&operation, &observed),
            expected,
            "{operation:?} {observed:?}"
        );
    }
}

struct Case {
    name: &'static str,
    operation: Operation,
    expected: &'static str,
    count: i32,
    observed: Observed,
    judgement: Judgement,
}

fn case(
    name: &'static str,
    operation: Operation,
    expected: &'static str,
    count: i32,
    observed: Observed,
    judgement: Judgement,
) -> Case {
    Case {
        name,
        operation,
        expected,
        count,
        observed,
        judgement,
    }
}

fn blocked(reason: BlockReason) -> Judgement {
    Judgement::Blocked(reason)
}

fn push_cases() -> Vec<Case> {
    use BlockReason::{ExternalStateDiverged, ReconcileUnverifiable};
    use Judgement::{Applied, NotApplied};
    vec![
        case("push at head", push(), EARLIER, 1, branch(HEAD), Applied),
        case(
            "first push at head",
            push(),
            "absent",
            0,
            branch(HEAD),
            Applied,
        ),
        case(
            "push at head after two sends",
            push(),
            EARLIER,
            2,
            branch(HEAD),
            Applied,
        ),
        case(
            "push at expected",
            push(),
            EARLIER,
            1,
            branch(EARLIER),
            NotApplied,
        ),
        case(
            "push absent as expected",
            push(),
            "absent",
            0,
            Observed::Branch(None),
            NotApplied,
        ),
        case(
            "push moved elsewhere",
            push(),
            EARLIER,
            0,
            branch(FOREIGN),
            blocked(ExternalStateDiverged),
        ),
        case(
            "push branch created by someone",
            push(),
            "absent",
            1,
            branch(FOREIGN),
            blocked(ExternalStateDiverged),
        ),
        case(
            "push branch deleted",
            push(),
            EARLIER,
            1,
            Observed::Branch(None),
            blocked(ExternalStateDiverged),
        ),
        case(
            "push at expected after two sends",
            push(),
            EARLIER,
            2,
            branch(EARLIER),
            blocked(ReconcileUnverifiable),
        ),
    ]
}

fn pr_open_cases() -> Vec<Case> {
    use BlockReason::{PayloadChanged, ReconcileUnverifiable, WrongTarget};
    use Judgement::{Applied, NotApplied};
    let expected = "no-pull-request";
    let now = "2026-12-14T10:00:00Z";
    let other_base = pull("release", "Add the widget", "It works.", now);
    let other_title = pull("main", "Other", "It works.", now);
    let other_body = pull("main", "Add the widget", "Other", now);
    let all_other = pull("release", "Other", "Other", now);
    vec![
        case(
            "open not found",
            pr_open(),
            expected,
            0,
            Observed::Pull(None),
            NotApplied,
        ),
        case(
            "open not found after one send",
            pr_open(),
            expected,
            1,
            Observed::Pull(None),
            NotApplied,
        ),
        case(
            "open found before any send",
            pr_open(),
            expected,
            0,
            same_pull(),
            blocked(WrongTarget),
        ),
        case("open found", pr_open(), expected, 1, same_pull(), Applied),
        case(
            "open found after two sends",
            pr_open(),
            expected,
            2,
            same_pull(),
            Applied,
        ),
        case(
            "open with another base",
            pr_open(),
            expected,
            1,
            other_base,
            blocked(WrongTarget),
        ),
        case(
            "open with another base and text",
            pr_open(),
            expected,
            1,
            all_other,
            blocked(WrongTarget),
        ),
        case(
            "open with another title",
            pr_open(),
            expected,
            1,
            other_title,
            blocked(PayloadChanged),
        ),
        case(
            "open with another body",
            pr_open(),
            expected,
            2,
            other_body,
            blocked(PayloadChanged),
        ),
        case(
            "open absent after two sends",
            pr_open(),
            expected,
            2,
            Observed::Pull(None),
            blocked(ReconcileUnverifiable),
        ),
    ]
}

fn pr_update_and_ci_cases() -> Vec<Case> {
    use BlockReason::{ExternalStateDiverged, ReconcileUnverifiable};
    use Judgement::{Applied, NotApplied};
    let expected = "2026-12-14T09:00:00.000000Z";
    let same = "2026-12-14T09:00:00Z";
    let later = "2026-12-14T10:00:00Z";
    let old = || pull("main", "Old", "Old body", same);
    let title = || pr_update(Some("New"), None);
    let both = || pr_update(Some("New"), Some("New body"));
    vec![
        case(
            "update title applied",
            title(),
            expected,
            1,
            pull("main", "New", "anything", later),
            Applied,
        ),
        case(
            "update body applied",
            pr_update(None, Some("New body")),
            expected,
            1,
            pull("main", "anything", "New body", later),
            Applied,
        ),
        case(
            "update both applied",
            both(),
            expected,
            2,
            pull("main", "New", "New body", later),
            Applied,
        ),
        case("update untouched", title(), expected, 1, old(), NotApplied),
        case(
            "update half applied but untouched",
            both(),
            expected,
            0,
            pull("main", "New", "Old body", same),
            NotApplied,
        ),
        case(
            "update edited by someone",
            title(),
            expected,
            1,
            pull("main", "Other", "Old body", later),
            blocked(ExternalStateDiverged),
        ),
        case(
            "update half applied and edited",
            both(),
            expected,
            0,
            pull("main", "New", "Other", later),
            blocked(ExternalStateDiverged),
        ),
        case(
            "update untouched after two sends",
            title(),
            expected,
            2,
            old(),
            blocked(ReconcileUnverifiable),
        ),
        case(
            "run found",
            ci(),
            HEAD,
            1,
            Observed::Run(Some(1001)),
            Applied,
        ),
        case(
            "run found after two sends",
            ci(),
            HEAD,
            2,
            Observed::Run(Some(1001)),
            Applied,
        ),
        case(
            "run missing",
            ci(),
            HEAD,
            0,
            Observed::Run(None),
            NotApplied,
        ),
        case(
            "run missing after one send",
            ci(),
            HEAD,
            1,
            Observed::Run(None),
            NotApplied,
        ),
        case(
            "run missing after two sends",
            ci(),
            HEAD,
            2,
            Observed::Run(None),
            blocked(ReconcileUnverifiable),
        ),
    ]
}

fn mismatched_cases() -> Vec<Case> {
    let unverifiable = || blocked(BlockReason::ReconcileUnverifiable);
    vec![
        case(
            "push with a pull",
            push(),
            "absent",
            0,
            Observed::Pull(None),
            unverifiable(),
        ),
        case(
            "push with a run",
            push(),
            "absent",
            1,
            Observed::Run(Some(1)),
            unverifiable(),
        ),
        case(
            "open with a branch",
            pr_open(),
            "no-pull-request",
            0,
            Observed::Branch(None),
            unverifiable(),
        ),
        case(
            "update without a pull",
            pr_update(Some("New"), None),
            "2026-12-14T09:00:00.000000Z",
            1,
            Observed::Pull(None),
            unverifiable(),
        ),
        case(
            "update with a run",
            pr_update(Some("New"), None),
            "2026-12-14T09:00:00.000000Z",
            1,
            Observed::Run(None),
            unverifiable(),
        ),
        case(
            "ci with a branch",
            ci(),
            HEAD,
            0,
            branch(HEAD),
            unverifiable(),
        ),
    ]
}

#[test]
fn judge_table() {
    assert_eq!(MAX_SENDS, 2);
    assert_eq!(SETTLE_AFTER, TimeDelta::seconds(60));
    assert_eq!(ABANDONED_AFTER, TimeDelta::seconds(300));
    let labels = [
        (
            BlockReason::ExternalStateDiverged,
            "external_state_diverged",
        ),
        (BlockReason::PayloadChanged, "payload_changed"),
        (BlockReason::WrongTarget, "wrong_target"),
        (BlockReason::ReconcileUnverifiable, "reconcile_unverifiable"),
    ];
    for (reason, label) in labels {
        assert_eq!(reason.as_str(), label);
    }

    let cases = [
        push_cases(),
        pr_open_cases(),
        pr_update_and_ci_cases(),
        mismatched_cases(),
    ];
    for case in cases.into_iter().flatten() {
        assert_eq!(
            judge(&case.operation, case.expected, case.count, &case.observed),
            case.judgement,
            "{}",
            case.name
        );
    }
}
