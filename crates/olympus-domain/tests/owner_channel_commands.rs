//! Pure rules of the bot commands, reminders and quiet hours (owner-channel T4, AC-04).

use chrono::{DateTime, Duration, NaiveTime, Utc};
use olympus_domain::{
    domain::status::RunStatus,
    ids::{ProjectId, RunId},
    inbox::InboxKind,
    owner_channel::{
        CommandReply, InboxLine, Locale, ParkedLine, ParsedCommand, PauseAllOutcome,
        ResumeAllOutcome, RunLine, TaskLine, UsageLine, in_quiet_hours, parse_command,
        reminder_due, render_command, task_key,
    },
};
use uuid::Uuid;

fn command(name: &str, args: &str) -> Option<ParsedCommand> {
    Some(ParsedCommand {
        name: name.to_owned(),
        args: args.to_owned(),
    })
}

#[test]
fn parse_command_cases() {
    let parsed = |text: &str| parse_command(text).map(|c| (c.name, c.args));
    let expect = |text: &str, want: Option<ParsedCommand>| {
        assert_eq!(parsed(text), want.map(|c| (c.name, c.args)), "{text}");
    };
    expect("/inbox@olympus_bot", command("inbox", ""));
    expect("/STATUS t-1", command("status", "t-1"));
    expect(
        &format!("/new {}", "a".repeat(300)),
        command("new", &"a".repeat(200)),
    );
    expect("hello", None);
    expect("/ inbox", None);
    assert_eq!(task_key("t-1").as_deref(), Some("T-1"));
    assert_eq!(task_key("T-1234567890"), None);
    assert_eq!(task_key("T-1 now"), None);
}

#[test]
fn render_usage_totals() {
    let line = |task_key: &str, usd_micros| UsageLine {
        task_key: task_key.to_owned(),
        usd_micros,
    };
    let reply = CommandReply::Usage(vec![line("T-1", Some(1_234_567)), line("T-2", None)]);
    assert_eq!(
        render_command(&reply, Locale::En),
        "Usage, last 24 hours\nT-1 · $1.23\nT-2 · usage not recorded\nTotal: $1.23"
    );
}

fn time(text: &str) -> NaiveTime {
    NaiveTime::parse_from_str(text, "%H:%M").expect("time")
}

#[test]
fn in_quiet_hours_table() {
    for (local, quiet) in [
        ("21:59", false),
        ("22:00", true),
        ("07:59", true),
        ("08:00", false),
    ] {
        assert_eq!(
            in_quiet_hours(time(local), time("22:00"), time("08:00")),
            quiet,
            "{local}"
        );
    }
    for local in ["00:00", "08:00", "12:00"] {
        assert!(
            !in_quiet_hours(time(local), time("08:00"), time("08:00")),
            "{local}"
        );
    }
}

#[test]
fn reminder_schedule() {
    let since: DateTime<Utc> = "2027-01-15T10:00:00Z".parse().expect("time");
    for (n, hours) in [(1, 1), (2, 4), (3, 28), (4, 52)] {
        assert_eq!(
            reminder_due(since, n),
            since + Duration::hours(hours),
            "{n}"
        );
    }
}

#[test]
fn every_reply_has_both_locales() {
    let now: DateTime<Utc> = "2027-01-15T10:00:00Z".parse().expect("time");
    let key = || "T-1".to_owned();
    let status = RunStatus::Running;
    let replies = [
        CommandReply::Inbox {
            total: 0,
            items: Vec::new(),
            now,
        },
        CommandReply::Inbox {
            total: 1,
            items: vec![InboxLine {
                kind: InboxKind::HumanDecision,
                task_key: key(),
                since: now,
            }],
            now,
        },
        CommandReply::Status(TaskLine {
            task_key: key(),
            title: "Title".to_owned(),
            state: "running".to_owned(),
            run: None,
            step: None,
        }),
        CommandReply::StatusUsage,
        CommandReply::UnknownTask(key()),
        CommandReply::Runs(Vec::new()),
        CommandReply::Runs(vec![RunLine {
            run_id: RunId(Uuid::nil()),
            project_id: ProjectId(Uuid::nil()),
            task_key: key(),
            status,
            reason: None,
            node_key: Some("qa".to_owned()),
        }]),
        CommandReply::Quota {
            max_active: 1,
            active: 0,
            paused_since: Some(now),
            parked: vec![ParkedLine {
                task_key: key(),
                resumes_at: None,
            }],
        },
        CommandReply::Usage(Vec::new()),
        CommandReply::PauseAll(PauseAllOutcome::Paused { previous: 6 }),
        CommandReply::PauseAll(PauseAllOutcome::AlreadyPaused),
        CommandReply::PauseAll(PauseAllOutcome::CapAlreadyZero),
        CommandReply::ResumeAll(ResumeAllOutcome::Resumed { restored: 6 }),
        CommandReply::ResumeAll(ResumeAllOutcome::NotPausedByBot { cap: 6 }),
        CommandReply::Paused { task_key: key() },
        CommandReply::AlreadyPaused { task_key: key() },
        CommandReply::NotRunning {
            task_key: key(),
            status,
        },
        CommandReply::ConfirmCancel { task_key: key() },
        CommandReply::Cancelling { task_key: key() },
        CommandReply::AlreadyFinished {
            task_key: key(),
            status,
        },
        CommandReply::AlreadyUsed { status },
        CommandReply::Expired { status },
        CommandReply::ChangedSince { status },
        CommandReply::UnknownButton,
    ];
    for reply in &replies {
        let en = render_command(reply, Locale::En);
        let uk = render_command(reply, Locale::Uk);
        assert!(
            !en.trim().is_empty() && !uk.trim().is_empty(),
            "{en:?} {uk:?}"
        );
        assert_ne!(en, uk);
    }
}
