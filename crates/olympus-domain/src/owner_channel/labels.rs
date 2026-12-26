//! Words shared by the command replies, the reminders and the digest.

use super::Locale;
use crate::{
    domain::status::{RunStatus, StepStatus},
    inbox::InboxKind,
};

pub(super) fn run_status(status: RunStatus, locale: Locale) -> &'static str {
    let uk = match status {
        RunStatus::Running => "виконується",
        RunStatus::Blocked => "заблоковано",
        RunStatus::Cancelling => "скасовується",
        RunStatus::Cancelled => "скасовано",
        RunStatus::Succeeded => "успішно",
        RunStatus::Failed => "невдало",
    };
    match locale {
        Locale::En => status.as_db_str(),
        Locale::Uk => uk,
    }
}

pub(super) fn step_status(status: StepStatus, locale: Locale) -> &'static str {
    let uk = match status {
        StepStatus::Pending => "очікує",
        StepStatus::Ready => "готовий",
        StepStatus::Claimed => "виконується",
        StepStatus::Blocked => "заблоковано",
        StepStatus::Waiting => "чекає рішення",
        StepStatus::Succeeded => "успішно",
        StepStatus::Failed => "невдало",
        StepStatus::Rejected => "відхилено",
        StepStatus::Cancelled => "скасовано",
    };
    match locale {
        Locale::En => status.as_db_str(),
        Locale::Uk => uk,
    }
}

pub(super) fn inbox_kind(kind: InboxKind, locale: Locale) -> &'static str {
    let (en, uk) = match kind {
        InboxKind::HumanDecision => ("Decision", "Рішення"),
        InboxKind::ProductionApproval => ("Production approval", "Погодження production"),
        InboxKind::RollbackApproval => ("Rollback approval", "Погодження відкату"),
        InboxKind::BlockedRun => ("Blocked run", "Заблокований запуск"),
        InboxKind::QuotaParked => ("Quota parked", "Очікує квоту"),
    };
    match locale {
        Locale::En => en,
        Locale::Uk => uk,
    }
}

/// Micro-dollars as dollars, rounded half up to two places.
pub(super) fn dollars(usd_micros: u64) -> String {
    let cents = usd_micros.saturating_add(5_000) / 10_000;
    format!("${}.{:02}", cents / 100, cents % 100)
}
