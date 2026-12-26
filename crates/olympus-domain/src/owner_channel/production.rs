//! The message of a pending production decision.

use super::{Locale, Notice, ReplyButton, plain, render_notice};
use crate::{
    redact::{Redactor, Surface},
    release::approval::approval_page_path,
};

const DIGEST_CHARS: usize = 12;
const DIGEST_HEX_CHARS: usize = 64;
const TARGET_CHARS: usize = 60;
const SHA_CHARS: usize = 40;

/// What the message shows about the candidate that waits for approval.
pub struct ProductionFacts<'a> {
    pub target: &'a str,
    pub image_digest: &'a str,
    pub source_sha: &'a str,
    pub qualified: bool,
}

/// The first characters of a well-formed `sha256:` digest, else `unknown`.
pub fn short_digest(digest: &str) -> String {
    digest
        .strip_prefix("sha256:")
        .filter(|hex| {
            hex.len() == DIGEST_HEX_CHARS
                && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
        .map_or_else(
            || "unknown".to_owned(),
            |hex| hex.chars().take(DIGEST_CHARS).collect(),
        )
}

/// The notice with the four facts and, when the approval page can be named, its link.
pub fn render_production(
    notice: &Notice,
    facts: Option<&ProductionFacts<'_>>,
    node_key: Option<&str>,
    origin: &str,
    redactor: &Redactor,
    locale: Locale,
) -> (String, Vec<Vec<ReplyButton>>) {
    let (head, buttons) = render_notice(notice, origin, redactor, locale);
    let pick = |en: &'static str, uk: &'static str| match locale {
        Locale::En => en,
        Locale::Uk => uk,
    };
    let clean =
        |value: &str, max: usize| plain(&redactor.redact(Surface::OutboxMessage, value), max);
    let unknown = || pick("unknown", "невідомо").to_owned();
    let target = facts.map_or_else(unknown, |f| clean(f.target, TARGET_CHARS));
    let image = facts.map_or_else(unknown, |f| short_digest(f.image_digest));
    let source = facts.map_or_else(unknown, |f| clean(f.source_sha, SHA_CHARS));
    let evidence = match facts.map(|f| f.qualified) {
        Some(true) => pick("passed", "пройдено"),
        Some(false) => pick("failed", "не пройдено"),
        None => pick("missing", "відсутні"),
    };
    let text = format!(
        "{head}\n{}: {target}\n{}: {image}\n{}: {source}\n{}: {evidence}",
        pick("Target", "Ціль"),
        pick("Image", "Образ"),
        pick("Source", "Коміт"),
        pick("Evidence", "Докази"),
    );
    let buttons = match (notice.project_id, notice.run_id, node_key) {
        (Some(project), Some(run), Some(node_key)) => vec![vec![ReplyButton::Url {
            text: pick("Open approval page", "Відкрити сторінку погодження").to_owned(),
            url: format!("{origin}{}", approval_page_path(project, run, node_key)),
        }]],
        _ => buttons,
    };
    (text, buttons)
}
