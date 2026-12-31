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
            "Link requested. Open Olympus in your browser and confirm the link on the Telegram page.",
            "Запит на привʼязку створено. Відкрийте Olympus у браузері та підтвердьте звʼязок із Telegram у розділі Telegram.",
        ),
        Msg::CodeInvalid => (
            "This link code is not valid. Create a new code on the Telegram page of Olympus.",
            "Цей код привʼязки недійсний. Створіть новий код в Olympus у розділі Telegram.",
        ),
        Msg::PendingConfirmation => (
            "Waiting for your confirmation in Olympus. Open the Telegram page and confirm the link.",
            "Очікуємо вашого підтвердження в Olympus. Відкрийте розділ Telegram і підтвердьте звʼязок.",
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
