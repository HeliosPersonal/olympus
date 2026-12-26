//! Pure rules of the run buttons and the texts of their replies (owner-channel T5, AC-05).

use chrono::{TimeZone, Utc};
use olympus_domain::{
    domain::status::RunStatus,
    owner_channel::{
        BotActionKind, CommandReply, Locale, RunChange, render_command, run_button_kinds,
    },
};

#[test]
fn run_buttons_by_state() {
    use BotActionKind::{CancelRunAsk, PauseRun, RerunStep, ResumeRun};
    let cases = [
        (RunStatus::Running, None, vec![PauseRun, CancelRunAsk]),
        (
            RunStatus::Blocked,
            Some("paused_by_owner"),
            vec![ResumeRun, CancelRunAsk],
        ),
        (
            RunStatus::Blocked,
            Some("rework_limit_reached"),
            vec![RerunStep, CancelRunAsk],
        ),
        (
            RunStatus::Blocked,
            Some("step_rejected"),
            vec![RerunStep, CancelRunAsk],
        ),
        (
            RunStatus::Blocked,
            Some("quota_exhausted"),
            vec![CancelRunAsk],
        ),
        (RunStatus::Blocked, None, vec![CancelRunAsk]),
        (RunStatus::Failed, Some("step_rejected"), vec![CancelRunAsk]),
        (RunStatus::Cancelling, None, vec![CancelRunAsk]),
    ];
    for (status, reason, expected) in cases {
        assert_eq!(
            run_button_kinds(status, reason),
            expected,
            "{status:?} {reason:?}"
        );
    }
    for (kind, name) in [(ResumeRun, "resume_run"), (RerunStep, "rerun_step")] {
        assert_eq!(kind.as_str(), name);
        assert_eq!(BotActionKind::parse(name), Some(kind));
    }
}

#[test]
fn new_replies_render_in_both_locales() {
    let change = |by_owner, channel: &str| RunChange {
        by_owner,
        channel: channel.to_owned(),
        at: Utc.with_ymd_and_hms(2026, 12, 24, 9, 5, 0).unwrap(),
    };
    let key = || "T-1".to_owned();
    let cases = [
        (
            CommandReply::Resumed {
                task_key: key(),
                readied: 2,
            },
            "Resumed T-1. 2 step(s) ready.",
            "Відновлено T-1. Готових кроків: 2.",
        ),
        (
            CommandReply::HeldAgain {
                task_key: key(),
                reason: "step_rejected".to_owned(),
            },
            "Not resumed: T-1 is held again (step_rejected).",
            "Не відновлено: T-1 знову утримується (step_rejected).",
        ),
        (
            CommandReply::Retried { task_key: key() },
            "Retrying T-1.",
            "Повторюємо T-1.",
        ),
        (
            CommandReply::ChangedBy {
                status: RunStatus::Running,
                change: change(true, "portal"),
            },
            "Changed since · running · by owner via portal at 09:05 UTC",
            "Стан уже змінився · виконується · власник через portal о 09:05 UTC",
        ),
        (
            CommandReply::ChangedBy {
                status: RunStatus::Blocked,
                change: change(false, "telegram"),
            },
            "Changed since · blocked · by system via telegram at 09:05 UTC",
            "Стан уже змінився · заблоковано · система через telegram о 09:05 UTC",
        ),
        (
            CommandReply::PortalOnly,
            "This is portal-only. Open Olympus.",
            "Це доступно лише в порталі. Відкрийте Olympus.",
        ),
    ];
    for (reply, en, uk) in cases {
        assert_eq!(render_command(&reply, Locale::En), en, "{reply:?}");
        assert_eq!(render_command(&reply, Locale::Uk), uk, "{reply:?}");
    }
}
