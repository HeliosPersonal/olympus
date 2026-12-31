//! Rendering of owner notifications (owner-channel T3, AC-03).

use std::sync::Arc;

use chrono::{TimeZone, Utc};
use olympus_domain::{
    ids::{ProjectId, RunId},
    owner_channel::{Locale, Notice, NoticeKind, ReplyButton, plain, render_notice},
    redact::{Redactor, SecretRegistry},
};
use uuid::Uuid;

const ORIGIN: &str = "https://olympus.example.test";
const ITEM: &str = "step:0195c000-0000-7000-8000-000000000001";

fn notice(kind: NoticeKind) -> Notice {
    Notice {
        kind,
        project_id: Some(ProjectId(Uuid::from_u128(1))),
        run_id: Some(RunId(Uuid::from_u128(2))),
        task_key: Some("T-1".into()),
        task_title: Some("A title".into()),
        reason: Some("A reason".into()),
        item_id: Some(ITEM.into()),
        resume_at: None,
        pr_number: Some(7),
        title: Some("Incident title".into()),
        outcome: Some("approved".into()),
        actor: Some("owner".into()),
        channel: Some("portal".into()),
        at: Some(Utc.with_ymd_and_hms(2026, 12, 24, 10, 30, 0).unwrap()),
        inbox_kind: None,
        digest: None,
    }
}

fn redactor(secrets: &[&str]) -> Redactor {
    let registry = SecretRegistry::new();
    for secret in secrets {
        registry.register("fixture", secret);
    }
    Redactor {
        registry: Arc::new(registry),
    }
}

fn render(notice: &Notice, redactor: &Redactor) -> (String, Vec<Vec<ReplyButton>>) {
    render_notice(notice, ORIGIN, redactor, Locale::En)
}

#[test]
fn plain_rules() {
    assert_eq!(plain("a\u{7}b\r\nc\u{2028}d", 80), "a b c d");
    assert_eq!(plain("  \u{202e}evil\u{2066}  text \t", 80), "evil text");
    assert_eq!(
        plain("see https://evil.example/x", 80),
        "see [link removed] evil.example/x"
    );
    let long = "x".repeat(81);
    assert_eq!(plain(&long, 80), format!("{}…", "x".repeat(79)));
    assert_eq!(plain(&"x".repeat(80), 80), "x".repeat(80));

    let mut big = notice(NoticeKind::DecisionNeeded);
    big.task_key = Some("k".repeat(2_000));
    let (text, _) = render(&big, &redactor(&[]));
    assert_eq!(text.chars().count(), 1_000, "{text}");

    let mut titled = notice(NoticeKind::DecisionNeeded);
    titled.task_title = Some(long);
    let (text, _) = render(&titled, &redactor(&[]));
    assert!(text.contains(&format!("{}…\n", "x".repeat(79))), "{text}");
}

#[test]
fn redactor_applies_to_titles() {
    let secret = "sentinel-secret-value-0123456789";
    let redactor = redactor(&[secret]);
    // Starts before the cut and ends after it: redaction must come first.
    let straddling = format!("{} {secret}", "y".repeat(60));
    let mut decision = notice(NoticeKind::DecisionNeeded);
    decision.task_title = Some(straddling);
    decision.reason = Some(format!("because {secret}"));
    let mut incident = notice(NoticeKind::Incident);
    incident.title = Some(format!("broken {secret}"));
    for notice in [decision, incident] {
        let (text, _) = render(&notice, &redactor);
        assert!(!text.contains("sentinel"), "{text}");
        assert!(text.contains("[REDACTED:"), "{text}");
    }
}

#[test]
fn links_are_under_origin() {
    let run = Uuid::from_u128(2).to_string();
    let inbox = format!("{ORIGIN}/#inbox/{ITEM}");
    let poc = format!("{ORIGIN}/#poc/{}", Uuid::from_u128(1));
    for (kind, url, start) in [
        (
            NoticeKind::DecisionNeeded,
            &inbox,
            "Decision needed · T-1\n",
        ),
        (
            NoticeKind::ProductionDecision,
            &inbox,
            "Production approval needed · T-1\n",
        ),
        (
            NoticeKind::RollbackDecision,
            &inbox,
            "Rollback approval needed · T-1\n",
        ),
        (NoticeKind::RunBlocked, &inbox, "Run blocked · T-1\n"),
        (NoticeKind::QuotaParked, &inbox, "Quota parked · T-1\n"),
        (NoticeKind::RunFailed, &poc, "Run failed · T-1\n"),
        (NoticeKind::TaskFinished, &poc, "Task finished · T-1\n"),
        (NoticeKind::CiFailed, &poc, "CI failed · T-1\n"),
        (
            NoticeKind::PullRequestOpened,
            &poc,
            "Pull request opened · T-1\nPR #7",
        ),
        (NoticeKind::Incident, &poc, "Production incident\n"),
    ] {
        let (text, buttons) = render(&notice(kind), &redactor(&[]));
        assert!(text.starts_with(start), "{text}");
        assert!(!text.contains("://"), "{text}");
        assert_eq!(
            buttons,
            vec![vec![ReplyButton::Url {
                text: "Open in Olympus".into(),
                url: url.clone(),
            }]]
        );
    }

    let (_, buttons) = render(&notice(NoticeKind::Digest), &redactor(&[]));
    assert_eq!(
        buttons,
        vec![vec![ReplyButton::Url {
            text: "Open in Olympus".into(),
            url: format!("{ORIGIN}/"),
        }]]
    );

    let (text, _) = render(&notice(NoticeKind::DecisionNeeded), &redactor(&[]));
    assert_eq!(
        text,
        format!(
            "Decision needed · T-1\nA title\nA reason\nRun {}",
            &run[..8]
        )
    );
    let (text, buttons) = render(&notice(NoticeKind::DecisionResolved), &redactor(&[]));
    assert_eq!(
        text,
        "Resolved · T-1\nOutcome: approved\nBy: owner via portal at 2026-12-24 10:30 UTC"
    );
    assert!(buttons.is_empty());
    let mut orphan = notice(NoticeKind::Incident);
    orphan.project_id = None;
    let (_, buttons) = render(&orphan, &redactor(&[]));
    assert_eq!(
        buttons,
        vec![vec![ReplyButton::Url {
            text: "Open in Olympus".into(),
            url: format!("{ORIGIN}/"),
        }]]
    );
}
