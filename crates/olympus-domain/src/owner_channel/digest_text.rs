//! The texts of the reminders and of the daily digest.

use super::{DigestPage, Locale, Notice, labels};

pub(super) fn reminder(notice: &Notice, key: &str, locale: Locale) -> String {
    let (title, since) = match locale {
        Locale::En => ("Reminder", "waiting since"),
        Locale::Uk => ("Нагадування", "очікує з"),
    };
    let kind = notice
        .inbox_kind
        .map(|kind| labels::inbox_kind(kind, locale))
        .unwrap_or_default();
    let at = notice
        .at
        .map(|at| at.format("%H:%M").to_string())
        .unwrap_or_default();
    format!("{title} · {key}\n{kind}: {since} {at} UTC")
}

pub(super) fn digest(page: Option<&DigestPage>, locale: Locale) -> String {
    let pick = |en: &'static str, uk: &'static str| match locale {
        Locale::En => en,
        Locale::Uk => uk,
    };
    let title = pick("Daily digest", "Щоденний підсумок");
    let Some(page) = page else {
        return title.to_owned();
    };
    let mut text = format!("{title} · {}", page.date.format("%Y-%m-%d"));
    if page.page == 1 {
        let usage = page.usage_usd_micros.map_or_else(
            || pick("usage not recorded yet", "витрати ще не записані").to_owned(),
            labels::dollars,
        );
        text.push_str(&format!(
            "\n{}: {}\n{}: {usage}\n{}: {} · {}: {} · {}: {} · {}: {}",
            pick("Bot actions", "Дії бота"),
            page.bot_actions,
            pick("Usage (24h)", "Витрати (24 год)"),
            pick("Finished", "Завершено"),
            page.finished,
            pick("Parked", "Чекають квоти"),
            page.parked,
            pick("Blocked", "Заблоковано"),
            page.blocked,
            pick("Pending decisions", "Рішення в черзі"),
            page.pending
        ));
    } else {
        text.push_str(&format!(
            " · {} {}/{}",
            pick("page", "сторінка"),
            page.page,
            page.pages
        ));
    }
    for line in &page.lines {
        text.push('\n');
        text.push_str(line);
    }
    text
}
