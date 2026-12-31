//! The text and the buttons of an owner notification: plain, redacted and truncated.

use std::sync::LazyLock;

use regex::Regex;

use super::{Locale, Notice, NoticeKind, ReplyButton, digest_text};
use crate::redact::{Redactor, Surface};

const MESSAGE_CHARS: usize = 1_000;
const TITLE_CHARS: usize = 80;
const INCIDENT_CHARS: usize = 120;

static UNPRINTABLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]").expect("a valid pattern"));
static SCHEME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b[a-z][a-z0-9+.-]*://").expect("a valid pattern"));

fn cap(text: String, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text;
    }
    let mut cut: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// One line of plain text without control characters or link schemes.
pub fn plain(s: &str, max_chars: usize) -> String {
    let spaced = UNPRINTABLE.replace_all(s, " ");
    let unlinked = SCHEME.replace_all(&spaced, "[link removed] ");
    let words: Vec<&str> = unlinked.split_whitespace().collect();
    cap(words.join(" "), max_chars)
}

/// The message of a notice. An absent text field renders as an empty string.
pub fn render_notice(
    notice: &Notice,
    origin: &str,
    redactor: &Redactor,
    locale: Locale,
) -> (String, Vec<Vec<ReplyButton>>) {
    // Redaction comes first, so that a cut cannot leave a part of a secret.
    let field = |value: &Option<String>, max: usize| {
        let value = value.as_deref().unwrap_or_default();
        plain(&redactor.redact(Surface::OutboxMessage, value), max)
    };
    let pick = |en: &'static str, uk: &'static str| match locale {
        Locale::En => en,
        Locale::Uk => uk,
    };
    let key = field(&notice.task_key, MESSAGE_CHARS);
    let title = field(&notice.task_title, TITLE_CHARS);
    let head = |en, uk| format!("{} · {key}\n{title}", pick(en, uk));

    let text = match notice.kind {
        NoticeKind::DecisionNeeded => {
            let run = notice.run_id.map(|id| id.0.to_string()).unwrap_or_default();
            format!(
                "{}\n{}\n{} {}",
                head("Decision needed", "Потрібне рішення"),
                field(&notice.reason, TITLE_CHARS),
                pick("Run", "Запуск"),
                run.get(..8).unwrap_or_default()
            )
        }
        NoticeKind::ProductionDecision => head(
            "Production approval needed",
            "Потрібне погодження production",
        ),
        NoticeKind::RollbackDecision => {
            head("Rollback approval needed", "Потрібне погодження відкату")
        }
        NoticeKind::RunBlocked => format!(
            "{}\n{}: {}",
            head("Run blocked", "Запуск заблоковано"),
            pick("Reason", "Причина"),
            field(&notice.reason, TITLE_CHARS)
        ),
        NoticeKind::QuotaParked => {
            let resumes = notice.resume_at.map_or_else(
                || pick("when the limit resets", "після скидання ліміту").to_owned(),
                |at| at.format("%H:%M UTC").to_string(),
            );
            format!(
                "{}\n{}: {resumes}",
                head("Quota parked", "Очікування квоти"),
                pick("Resumes", "Відновлення")
            )
        }
        NoticeKind::RunFailed => head("Run failed", "Запуск не вдався"),
        NoticeKind::TaskFinished => head("Task finished", "Задачу завершено"),
        NoticeKind::CiFailed => head("CI failed", "CI не пройшов"),
        NoticeKind::PullRequestOpened => format!(
            "{} · {key}\nPR #{}",
            pick("Pull request opened", "Відкрито pull request"),
            notice.pr_number.map(|n| n.to_string()).unwrap_or_default()
        ),
        NoticeKind::Incident => format!(
            "{}\n{}",
            pick("Production incident", "Інцидент у production"),
            field(&notice.title, INCIDENT_CHARS)
        ),
        NoticeKind::Reminder => digest_text::reminder(notice, &key, locale),
        NoticeKind::Digest => digest_text::digest(notice.digest.as_ref(), locale),
        NoticeKind::DecisionResolved => format!(
            "{} · {key}\n{}: {}\n{}: {} {} {} {} {} UTC",
            pick("Resolved", "Вирішено"),
            pick("Outcome", "Результат"),
            field(&notice.outcome, TITLE_CHARS),
            pick("By", "Хто"),
            field(&notice.actor, TITLE_CHARS),
            pick("via", "через"),
            field(&notice.channel, TITLE_CHARS),
            pick("at", "о"),
            notice
                .at
                .map(|at| at.format("%Y-%m-%d %H:%M").to_string())
                .unwrap_or_default()
        ),
    };

    let path = match notice.kind {
        NoticeKind::DecisionResolved => None,
        NoticeKind::DecisionNeeded
        | NoticeKind::ProductionDecision
        | NoticeKind::RollbackDecision
        | NoticeKind::RunBlocked
        | NoticeKind::QuotaParked
        | NoticeKind::Reminder => Some(crate::inbox::deep_link(
            notice.item_id.as_deref().unwrap_or_default(),
        )),
        // A summary of everything, so it opens the portal and not one list.
        NoticeKind::Digest => Some("/".to_owned()),
        NoticeKind::RunFailed
        | NoticeKind::TaskFinished
        | NoticeKind::CiFailed
        | NoticeKind::PullRequestOpened
        | NoticeKind::Incident => Some(
            notice
                .project_id
                .map_or_else(|| "/".to_owned(), |id| format!("/#poc/{}", id.0)),
        ),
    };
    let buttons = path
        .map(|path| {
            vec![vec![ReplyButton::Url {
                text: pick("Open in Olympus", "Відкрити в Olympus").to_owned(),
                url: format!("{origin}{path}"),
            }]]
        })
        .unwrap_or_default();
    (cap(text, MESSAGE_CHARS), buttons)
}
