//! Message catalogue of the owner channel.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Locale {
    En,
    Uk,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Msg {
    BindingRequested,
    CodeInvalid,
    PendingConfirmation,
    Unlinked,
    AlreadyBound,
    UnknownCommand,
}

pub fn render(msg: &Msg, locale: Locale) -> String {
    let (en, uk) = match msg {
        Msg::BindingRequested => (
            "Link requested. Open Olympus in your browser and confirm the Telegram link under Account → Telegram.",
            "Запит на привʼязку створено. Відкрийте Olympus у браузері та підтвердьте звʼязок із Telegram у розділі Account → Telegram.",
        ),
        Msg::CodeInvalid => (
            "This link code is not valid. Create a new code in Olympus under Account → Telegram.",
            "Цей код привʼязки недійсний. Створіть новий код в Olympus у розділі Account → Telegram.",
        ),
        Msg::PendingConfirmation => (
            "Waiting for your confirmation in Olympus. Open Account → Telegram and confirm the link.",
            "Очікуємо вашого підтвердження в Olympus. Відкрийте Account → Telegram і підтвердьте звʼязок.",
        ),
        Msg::Unlinked => (
            "Telegram link removed. Commands no longer work from this chat.",
            "Звʼязок із Telegram видалено. Команди з цього чату більше не працюють.",
        ),
        Msg::AlreadyBound => ("This chat is already linked.", "Цей чат уже привʼязано."),
        Msg::UnknownCommand => (
            "Unknown command. Try /inbox.",
            "Невідома команда. Спробуйте /inbox.",
        ),
    };
    match locale {
        Locale::En => en,
        Locale::Uk => uk,
    }
    .to_owned()
}
