//! The decision timeline of the run: printed for the evidence and checked against the history
//! and the audit.

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::support::{World, within};

/// Prints the evidence lines and checks the timeline.
#[allow(clippy::print_stdout)]
pub async fn record(
    world: &World,
    run: Uuid,
    task_id: &str,
    approval_step: Uuid,
    started: DateTime<Utc>,
) {
    let messages: Vec<String> = world
        .fake
        .messages()
        .iter()
        .map(|message| message.message_id.to_string())
        .collect();
    println!(
        "IDS task={task_id} run={run} approval_step={approval_step} messages={}",
        messages.join(",")
    );

    let history: Vec<(String, String)> = within(
        sqlx::query_as(
            "SELECT event_name, actor FROM olympus.execution_history WHERE run_id = $1 ORDER BY seq",
        )
        .bind(run)
        .fetch_all(&world.db.admin),
    )
    .await
    .expect("the execution history");
    let audit: Vec<(String, String)> = within(
        sqlx::query_as(
            "SELECT event_name, actor FROM olympus.audit_event WHERE event_name LIKE 'telegram.%' OR event_name = 'capacity.agent_jobs.changed' ORDER BY seq",
        )
        .fetch_all(&world.db.admin),
    )
    .await
    .expect("the audit events");

    for (index, (name, actor)) in history.iter().chain(audit.iter()).enumerate() {
        println!("TIMELINE {} {name} {actor}", index + 1);
    }

    let history_names: Vec<&str> = history.iter().map(|(name, _)| name.as_str()).collect();
    assert!(
        history_names.contains(&"workflow.run.rerun_started"),
        "{history_names:?}"
    );
    let audit_names: Vec<&str> = audit.iter().map(|(name, _)| name.as_str()).collect();
    for expected in [
        "telegram.command.executed",
        "telegram.action.applied",
        "capacity.agent_jobs.changed",
    ] {
        assert!(audit_names.contains(&expected), "{audit_names:?}");
    }

    let owner_rows_without_telegram: i64 = within(
        sqlx::query_scalar(
            "SELECT count(*) FROM olympus.execution_history WHERE run_id = $1 AND actor LIKE 'owner:%' AND occurred_at >= $2 AND payload ? 'channel' AND payload->>'channel' <> 'telegram'",
        )
        .bind(run)
        .bind(started)
        .fetch_one(&world.db.admin),
    )
    .await
    .expect("the owner rows");
    assert_eq!(owner_rows_without_telegram, 0);

    println!("SKIPPED live Telegram coverage: owner-gated");
}
