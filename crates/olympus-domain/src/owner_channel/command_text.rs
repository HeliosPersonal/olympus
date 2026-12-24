//! The texts of the command replies in both locales.

use chrono::{DateTime, Utc};

use super::{Locale, PauseAllOutcome, ResumeAllOutcome, RunChange, age, labels};
use crate::{
    domain::status::{RunStatus, StepStatus},
    ids::{ProjectId, RunId},
    inbox::InboxKind,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboxLine {
    pub kind: InboxKind,
    pub task_key: String,
    pub since: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunLine {
    pub run_id: RunId,
    pub project_id: ProjectId,
    pub task_key: String,
    pub status: RunStatus,
    pub reason: Option<String>,
    pub node_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskLine {
    pub task_key: String,
    pub title: String,
    pub state: String,
    pub run: Option<(RunStatus, Option<String>)>,
    pub step: Option<(String, StepStatus)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParkedLine {
    pub task_key: String,
    pub resumes_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageLine {
    pub task_key: String,
    pub usd_micros: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandReply {
    Inbox {
        total: i64,
        items: Vec<InboxLine>,
        now: DateTime<Utc>,
    },
    Status(TaskLine),
    StatusUsage,
    UnknownTask(String),
    Runs(Vec<RunLine>),
    Quota {
        max_active: i32,
        active: i64,
        paused_since: Option<DateTime<Utc>>,
        parked: Vec<ParkedLine>,
    },
    Usage(Vec<UsageLine>),
    PauseAll(PauseAllOutcome),
    ResumeAll(ResumeAllOutcome),
    Paused {
        task_key: String,
    },
    AlreadyPaused {
        task_key: String,
    },
    NotRunning {
        task_key: String,
        status: RunStatus,
    },
    ConfirmCancel {
        task_key: String,
    },
    Cancelling {
        task_key: String,
    },
    AlreadyFinished {
        task_key: String,
        status: RunStatus,
    },
    AlreadyUsed {
        status: RunStatus,
    },
    Expired {
        status: RunStatus,
    },
    ChangedSince {
        status: RunStatus,
    },
    UnknownButton,
    Resumed {
        task_key: String,
        readied: usize,
    },
    HeldAgain {
        task_key: String,
        reason: String,
    },
    Retried {
        task_key: String,
    },
    ChangedBy {
        status: RunStatus,
        change: RunChange,
    },
    PortalOnly,
}

pub fn render_command(reply: &CommandReply, locale: Locale) -> String {
    let pick = |en: &str, uk: &str| match locale {
        Locale::En => en.to_owned(),
        Locale::Uk => uk.to_owned(),
    };
    let status = |status: RunStatus| labels::run_status(status, locale);
    let reason = |reason: &Option<String>| {
        reason
            .as_ref()
            .map(|reason| format!(" · {reason}"))
            .unwrap_or_default()
    };
    match reply {
        CommandReply::Inbox { total: 0, .. } => pick("Inbox is empty", "Вхідні порожні"),
        CommandReply::Inbox { total, items, now } => {
            let mut text = format!("{} ({total})", pick("Inbox", "Вхідні"));
            for (n, item) in (1..).zip(items) {
                text.push_str(&format!(
                    "\n{n}. {} · {} · {}",
                    labels::inbox_kind(item.kind, locale),
                    item.task_key,
                    age(item.since, *now)
                ));
            }
            text
        }
        CommandReply::Status(task) => {
            let none = pick("none", "немає");
            let run = task.run.as_ref().map_or_else(
                || none.clone(),
                |(found, why)| format!("{}{}", status(*found), reason(why)),
            );
            let step = task.step.as_ref().map_or_else(
                || none.clone(),
                |(node, found)| format!("{node} ({})", labels::step_status(*found, locale)),
            );
            format!(
                "{} · {}\n{}: {}\n{}: {run}\n{}: {step}",
                task.task_key,
                task.title,
                pick("State", "Стан"),
                task.state,
                pick("Run", "Запуск"),
                pick("Step", "Крок")
            )
        }
        CommandReply::StatusUsage => pick("Usage: /status T-12", "Використання: /status T-12"),
        CommandReply::UnknownTask(key) => {
            format!("{} {key}", pick("No task", "Немає задачі"))
        }
        CommandReply::Runs(runs) if runs.is_empty() => {
            pick("No active runs", "Немає активних запусків")
        }
        CommandReply::Runs(runs) => {
            let line = |run: &RunLine| {
                let node = run
                    .node_key
                    .as_ref()
                    .map(|node| format!(" · {node}"))
                    .unwrap_or_default();
                format!(
                    "{} · {}{}{node}",
                    run.task_key,
                    status(run.status),
                    reason(&run.reason)
                )
            };
            runs.iter().map(line).collect::<Vec<_>>().join("\n")
        }
        CommandReply::Quota {
            max_active,
            active,
            paused_since,
            parked,
        } => {
            let mut text = format!(
                "{}: {max_active} ({} {active})",
                pick("Agent Job cap", "Ліміт Agent Job"),
                pick("active", "активних")
            );
            if let Some(since) = paused_since {
                text.push_str(&format!(
                    "\n{} {} UTC",
                    pick("Paused from Telegram since", "Призупинено з Telegram з"),
                    since.format("%H:%M")
                ));
            }
            for line in parked {
                let when = line.resumes_at.map_or_else(
                    || pick("resume time unknown", "час відновлення невідомий"),
                    |at| {
                        format!(
                            "{} {} UTC",
                            pick("resumes", "відновиться о"),
                            at.format("%H:%M")
                        )
                    },
                );
                text.push_str(&format!("\n{} · {when}", line.task_key));
            }
            text
        }
        CommandReply::Usage(lines) => {
            let mut text = pick("Usage, last 24 hours", "Витрати за останні 24 години");
            for line in lines {
                let cost = line.usd_micros.map_or_else(
                    || pick("usage not recorded", "витрати не записані"),
                    labels::dollars,
                );
                text.push_str(&format!("\n{} · {cost}", line.task_key));
            }
            let total = lines
                .iter()
                .filter_map(|line| line.usd_micros)
                .reduce(u64::saturating_add)
                .map_or_else(
                    || pick("usage not recorded yet", "витрати ще не записані"),
                    labels::dollars,
                );
            format!("{text}\n{}: {total}", pick("Total", "Разом"))
        }
        CommandReply::PauseAll(PauseAllOutcome::Paused { .. }) => pick(
            "All work paused. New agent Jobs are not started; running steps finish.",
            "Усю роботу призупинено. Нові Agent Job не запускаються; поточні кроки завершаться.",
        ),
        CommandReply::PauseAll(PauseAllOutcome::AlreadyPaused) => {
            pick("Already paused.", "Уже призупинено.")
        }
        CommandReply::PauseAll(PauseAllOutcome::CapAlreadyZero) => {
            pick("The Job cap is already 0.", "Ліміт Job уже 0.")
        }
        CommandReply::ResumeAll(ResumeAllOutcome::Resumed { restored }) => format!(
            "{} {restored}.",
            pick(
                "Work resumed. Job cap restored to",
                "Роботу відновлено. Ліміт Job повернуто до"
            )
        ),
        CommandReply::ResumeAll(ResumeAllOutcome::NotPausedByBot { cap }) => format!(
            "{} {cap}.",
            pick(
                "Not paused from Telegram. Job cap is",
                "Не призупинено з Telegram. Ліміт Job:"
            )
        ),
        CommandReply::Paused { task_key } => {
            format!("{} {task_key}.", pick("Paused", "Призупинено"))
        }
        CommandReply::AlreadyPaused { task_key } => format!(
            "{task_key} {}",
            pick("is already paused.", "уже призупинено.")
        ),
        CommandReply::NotRunning {
            task_key,
            status: found,
        } => format!(
            "{task_key} {} ({}).",
            pick("is not running", "не виконується"),
            status(*found)
        ),
        CommandReply::ConfirmCancel { task_key } => format!(
            "{} {task_key}? {}",
            pick("Cancel", "Скасувати"),
            pick(
                "Completed results are kept.",
                "Готові результати зберігаються."
            )
        ),
        CommandReply::Cancelling { task_key } => format!(
            "{} {task_key}. {}",
            pick("Cancelling", "Скасовується"),
            pick(
                "Completed results are kept.",
                "Готові результати зберігаються."
            )
        ),
        CommandReply::AlreadyFinished {
            task_key,
            status: found,
        } => format!(
            "{task_key} {} {}.",
            pick("is already", "уже у стані"),
            status(*found)
        ),
        CommandReply::AlreadyUsed { status: found } => format!(
            "{} · {}",
            pick("Already used", "Уже використано"),
            status(*found)
        ),
        CommandReply::Expired { status: found } => {
            format!("{} · {}", pick("Expired", "Прострочено"), status(*found))
        }
        CommandReply::ChangedSince { status: found } => format!(
            "{} · {}",
            pick("Changed since", "Стан уже змінився"),
            status(*found)
        ),
        CommandReply::UnknownButton => pick("This button is unknown.", "Невідома кнопка."),
        CommandReply::Resumed { task_key, readied } => match locale {
            Locale::En => format!("Resumed {task_key}. {readied} step(s) ready."),
            Locale::Uk => format!("Відновлено {task_key}. Готових кроків: {readied}."),
        },
        CommandReply::HeldAgain { task_key, reason } => match locale {
            Locale::En => format!("Not resumed: {task_key} is held again ({reason})."),
            Locale::Uk => format!("Не відновлено: {task_key} знову утримується ({reason})."),
        },
        CommandReply::Retried { task_key } => {
            format!("{} {task_key}.", pick("Retrying", "Повторюємо"))
        }
        CommandReply::ChangedBy {
            status: found,
            change,
        } => {
            let who = if change.by_owner {
                pick("owner", "власник")
            } else {
                pick("system", "система")
            };
            let channel = &change.channel;
            let at = change.at.format("%H:%M");
            let head = format!(
                "{} · {}",
                pick("Changed since", "Стан уже змінився"),
                status(*found)
            );
            match locale {
                Locale::En => format!("{head} · by {who} via {channel} at {at} UTC"),
                Locale::Uk => format!("{head} · {who} через {channel} о {at} UTC"),
            }
        }
        CommandReply::PortalOnly => pick(
            "This is portal-only. Open Olympus.",
            "Це доступно лише в порталі. Відкрийте Olympus.",
        ),
    }
}
