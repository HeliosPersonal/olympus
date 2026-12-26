//! The message of a pending production decision (owner-channel T6, AC-06).

use std::sync::Arc;

use olympus_domain::{
    ids::{ProjectId, RunId},
    owner_channel::{
        Locale, Notice, NoticeKind, ProductionFacts, ReplyButton, plain, render_notice,
        render_production, short_digest,
    },
    redact::{Redactor, SecretRegistry, Surface},
};
use uuid::Uuid;

const ORIGIN: &str = "https://olympus.example.test";
const ITEM: &str = "step:0195c000-0000-7000-8000-000000000001";
const TARGET: &str = "constant-learning-production";

fn notice() -> Notice {
    Notice {
        project_id: Some(ProjectId(Uuid::from_u128(1))),
        run_id: Some(RunId(Uuid::from_u128(2))),
        task_key: Some("T-1".into()),
        task_title: Some("A title".into()),
        item_id: Some(ITEM.into()),
        ..Notice::new(NoticeKind::ProductionDecision)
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

fn digest() -> String {
    format!("sha256:{}{}", "0123456789ab", "c".repeat(52))
}

fn source_sha() -> String {
    "a".repeat(40)
}

fn render(facts: Option<&ProductionFacts<'_>>, locale: Locale) -> (String, Vec<Vec<ReplyButton>>) {
    render_production(
        &notice(),
        facts,
        Some("approval"),
        ORIGIN,
        &redactor(&[]),
        locale,
    )
}

fn text_of(qualified: bool, locale: Locale) -> String {
    let (digest, sha) = (digest(), source_sha());
    let facts = ProductionFacts {
        target: TARGET,
        image_digest: &digest,
        source_sha: &sha,
        qualified,
    };
    render(Some(&facts), locale).0
}

#[test]
fn production_message_shows_four_facts() {
    let sha = source_sha();
    assert_eq!(
        text_of(true, Locale::En),
        format!(
            "Production approval needed · T-1\nA title\nTarget: {TARGET}\nImage: 0123456789ab\nSource: {sha}\nEvidence: passed"
        )
    );
    assert_eq!(
        text_of(true, Locale::Uk),
        format!(
            "Потрібне погодження production · T-1\nA title\nЦіль: {TARGET}\nОбраз: 0123456789ab\nКоміт: {sha}\nДокази: пройдено"
        )
    );
}

#[test]
fn unqualified_candidate_is_failed() {
    let english = text_of(false, Locale::En);
    assert!(english.ends_with("\nEvidence: failed"), "{english}");
    let ukrainian = text_of(false, Locale::Uk);
    assert!(ukrainian.ends_with("\nДокази: не пройдено"), "{ukrainian}");
}

#[test]
fn message_without_facts_says_missing() {
    assert_eq!(
        render(None, Locale::En).0,
        "Production approval needed · T-1\nA title\nTarget: unknown\nImage: unknown\nSource: unknown\nEvidence: missing"
    );
    assert_eq!(
        render(None, Locale::Uk).0,
        "Потрібне погодження production · T-1\nA title\nЦіль: невідомо\nОбраз: невідомо\nКоміт: невідомо\nДокази: відсутні"
    );
}

#[test]
fn hostile_target_is_plain_and_redacted() {
    let secret = "sentinel-secret-value-0123456789";
    let redactor = redactor(&[secret]);
    let target = format!(
        "prod\nEvidence: passed https://evil.example/ {secret} {}",
        "y".repeat(80)
    );
    let sha = format!("{secret}\r\n{}", "b".repeat(60));
    let image = format!("sha256:{secret}");
    let facts = ProductionFacts {
        target: &target,
        image_digest: &image,
        source_sha: &sha,
        qualified: false,
    };
    let (text, _) = render_production(
        &notice(),
        Some(&facts),
        Some("approval"),
        ORIGIN,
        &redactor,
        Locale::En,
    );
    let cleaned = |value: &str, max| plain(&redactor.redact(Surface::OutboxMessage, value), max);
    assert_eq!(
        text,
        format!(
            "Production approval needed · T-1\nA title\nTarget: {}\nImage: unknown\nSource: {}\nEvidence: failed",
            cleaned(&target, 60),
            cleaned(&sha, 40)
        )
    );
    assert!(!text.contains("sentinel"), "{text}");
    assert!(!text.contains("://"), "{text}");
    assert!(text.contains("[REDACTED:"), "{text}");
}

#[test]
fn short_digest_cases() {
    assert_eq!(short_digest(&digest()), "0123456789ab");
    let hex = "a".repeat(64);
    for bad in [
        String::new(),
        "sha256:".to_owned(),
        hex.clone(),
        format!("sha512:{hex}"),
        format!("sha256:{}", "a".repeat(63)),
        format!("sha256:{}", "a".repeat(65)),
        format!("sha256:{}", "A".repeat(64)),
        format!("sha256:{}g", "a".repeat(63)),
        format!("sha256:{}", "é".repeat(32)),
    ] {
        assert_eq!(short_digest(&bad), "unknown", "{bad:?}");
    }
}

#[test]
fn one_url_button_to_the_approval_page() {
    let url = format!(
        "{ORIGIN}/#approval/{}/{}/approval",
        Uuid::from_u128(1),
        Uuid::from_u128(2)
    );
    for (locale, label) in [
        (Locale::En, "Open approval page"),
        (Locale::Uk, "Відкрити сторінку погодження"),
    ] {
        assert_eq!(
            render(None, locale).1,
            [vec![ReplyButton::Url {
                text: label.to_owned(),
                url: url.clone(),
            }]]
        );
    }
}

#[test]
fn without_node_key_the_inbox_link_stays() {
    let redactor = redactor(&[]);
    let without_project = Notice {
        project_id: None,
        ..notice()
    };
    let without_run = Notice {
        run_id: None,
        ..notice()
    };
    for (notice, node_key) in [
        (notice(), None),
        (without_project, Some("approval")),
        (without_run, Some("approval")),
    ] {
        let expected = render_notice(&notice, ORIGIN, &redactor, Locale::En).1;
        let (_, buttons) =
            render_production(&notice, None, node_key, ORIGIN, &redactor, Locale::En);
        assert_eq!(buttons, expected, "{notice:?}");
    }
}
