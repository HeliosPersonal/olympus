//! Process-control actions from Telegram with single-use tokens (owner-channel T5, AC-05).

// The world of the command cases is shared; these cases do not use all of it.
#[allow(dead_code)]
#[path = "telegram_commands/support.rs"]
mod support;

use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use olympus_app::{
    execution::{Claim, StepEngine, WorkQueue},
    owner_channel::{ActionTokens, NewAction, OutboxProjector},
};
use olympus_domain::{
    clock::Clock,
    domain::{actor::Actor, status::RunStatus},
    ids::{ProjectId, RunId},
    owner_channel::{
        BotActionKind, CommandReply, InboundUpdate, Locale, Reply, ReplyButton, Target,
        render_command,
    },
    storage::claims::{ClaimConfig, ClaimRef},
    workflow::{
        failure::FailureClass,
        graph::WorkflowGraph,
        semantics::SemanticsPolicy,
        step_result::{StepReceipt, StepResult},
    },
};
use olympus_postgres::{
    PgExecution,
    outbox::PgOutbox,
    owner_channel::PgActionTokens,
    workflow::{
        revisions::publish_revision,
        signals::{NewSignal, SignalKind, record_signal},
        start_run::{RequestKey, StartRunCommand, start_run_with_policy},
    },
};
use olympus_testkit::{
    fixtures,
    owner_channel::{insert_observer, session_for, timeless_preferences, update_message},
};
use serde_json::{Value, json};
use tokio::task::JoinSet;

use crate::support::*;

const PORTAL_ONLY: &str = "This is portal-only. Open Olympus.";
const PORTAL_WORDS: [&str; 20] = [
    "accept",
    "reject",
    "new",
    "failover",
    "budget",
    "config",
    "settings",
    "secret",
    "secrets",
    "member",
    "members",
    "policy",
    "policies",
    "workflow",
    "workflows",
    "profile",
    "profiles",
    "integration",
    "integrations",
    "environment",
];

/// A run of its own project and task, driven through the engine.
struct Flow {
    project: ProjectId,
    run: RunId,
    engine: PgExecution,
}

async fn flow(world: &World, key: &str, nodes: &[(&str, &str)], edges: &[(&str, &str)]) -> Flow {
    let db = &world.db;
    let slug = format!("flow-{}", key.to_lowercase());
    let project = fixtures::insert_project(db, &slug).await;
    let task = fixtures::insert_task(db, project, key, "Task").await;
    let nodes: Vec<Value> = nodes
        .iter()
        .map(|(key, kind)| json!({"key":key,"kind":kind,"title":key,"role":null,"config":{}}))
        .collect();
    let edges: Vec<Value> = edges
        .iter()
        .map(|(from, to)| json!({"from":from,"to":to,"kind":"next","max_iterations":null}))
        .collect();
    let graph: WorkflowGraph =
        serde_json::from_value(json!({"schema_version":1,"nodes":nodes,"edges":edges}))
            .expect("graph");
    within(publish_revision(
        &db.app,
        world.clock.as_ref(),
        project,
        "w",
        &graph,
        &Actor::System,
    ))
    .await
    .expect("publish");
    let command = StartRunCommand {
        project_id: project,
        request_key: RequestKey::try_from(slug.as_str()).expect("key"),
        task_id: task.id,
        expected_task_revision: 1,
        workflow_key: "w".into(),
        expected_workflow_revision: None,
        source_revision: "a".repeat(40),
        role_policy: serde_json::from_value(json!({"schema_version":1,"roles":{}})).expect("policy"),
        budget: serde_json::from_value(json!({"schema_version":1,"max_wall_clock_ms":7200000,"max_attempts_per_step":3,"max_cost_usd_micros":null})).expect("budget"),
        route: serde_json::from_value(json!({"schema_version":1,"kind":"production_only","targets":["production"]})).expect("route"),
        actor: Actor::System,
    };
    let run = within(start_run_with_policy(
        &db.app,
        world.clock.as_ref(),
        command,
        &SemanticsPolicy::release(),
    ))
    .await
    .expect("start")
    .run
    .id;
    Flow {
        project,
        run,
        engine: PgExecution::new(db.app.clone(), world.clock.clone()),
    }
}

impl Flow {
    async fn claim(&self) -> Claim {
        within(self.engine.claim_next("worker", &ClaimConfig::default()))
            .await
            .expect("claim")
            .expect("a claimable step")
    }

    async fn succeed(&self, claim: &Claim) {
        self.commit(claim, StepResult::Succeeded).await;
    }

    async fn commit(&self, claim: &Claim, result: StepResult) {
        let receipt = StepReceipt {
            claim: ClaimRef {
                step_id: claim.step_id,
                fencing_token: claim.fencing_token,
            },
            result,
            artifacts: vec![],
            detail: json!({}),
        };
        within(
            self.engine
                .commit_result(&Actor::Orchestrator("worker".into()), receipt),
        )
        .await
        .expect("commit");
    }

    async fn reject(&self, world: &World) {
        let signal = NewSignal {
            project_id: self.project,
            run_id: self.run,
            node_key: "approval".into(),
            iteration: None,
            correlation_id: "decision".into(),
            kind: SignalKind::Approval,
            source: Actor::Owner(world.owner),
            payload: json!({"decision":"rejected"}),
        };
        within(record_signal(&world.db.app, world.clock.as_ref(), signal))
            .await
            .expect("reject");
    }

    fn resume_uri(&self) -> String {
        format!(
            "/api/v1/projects/{}/runs/{}/resume",
            self.project.0, self.run.0
        )
    }
}

/// A flow whose human step waits for a decision.
async fn waiting_flow(world: &World, key: &str) -> Flow {
    let flow = flow(
        world,
        key,
        &[("approval", "human"), ("ship", "operation")],
        &[("approval", "ship")],
    )
    .await;
    let approval = flow.claim().await;
    within(flow.engine.begin_wait(&approval))
        .await
        .expect("wait");
    flow
}

/// A run blocked with `step_rejected`.
async fn rejected_flow(world: &World, key: &str) -> Flow {
    let flow = waiting_flow(world, key).await;
    flow.reject(world).await;
    assert_eq!(
        world.run_state(flow.run.0).await,
        blocked("step_rejected"),
        "fixture"
    );
    flow
}

fn blocked(reason: &str) -> (String, Option<String>) {
    ("blocked".to_owned(), Some(reason.to_owned()))
}

fn running() -> (String, Option<String>) {
    ("running".to_owned(), None)
}

fn said(reply: &CommandReply) -> String {
    render_command(reply, Locale::En)
}

fn changed_since(status: RunStatus) -> String {
    said(&CommandReply::ChangedSince { status })
}

fn changed_by(status: RunStatus, channel: &str, at: DateTime<Utc>) -> String {
    format!(
        "{} · by owner via {channel} at {} UTC",
        changed_since(status),
        at.format("%H:%M")
    )
}

/// Presses the button labelled `label` of a fresh `/runs` list.
async fn tap(world: &World, label: &str) -> Vec<Reply> {
    let replies = world.send("/runs").await;
    world.press(&data(&replies, label)).await
}

fn tick(world: &World) {
    world.clock.advance(Duration::seconds(1));
}

async fn issue(world: &World, run: RunId, action: BotActionKind) -> String {
    let tokens = PgActionTokens::new(world.db.app.clone(), world.clock.clone());
    within(tokens.issue(NewAction {
        member_id: world.owner,
        chat_id: USER,
        decision_key: format!("run:{}", run.0),
        action,
        target: Target::Run(run),
        ttl_secs: 86_400,
    }))
    .await
    .expect("issue")
}

/// Every row that a refused action must leave alone.
async fn state(world: &World) -> Vec<Value> {
    let mut rows = Vec::new();
    for table in ["run", "step", "execution_history"] {
        rows.extend(
            world
                .json(&format!(
                    "SELECT to_jsonb(t) FROM olympus.{table} t ORDER BY id"
                ))
                .await,
        );
    }
    rows
}

async fn signals(world: &World) -> i64 {
    world.count("SELECT count(*) FROM olympus.signal").await
}

async fn history_count(world: &World, run: RunId, event: &str) -> i64 {
    world
        .count(&format!(
            "SELECT count(*) FROM olympus.execution_history WHERE run_id = '{}' AND event_name = '{event}'",
            run.0
        ))
        .await
}

async fn bot_actions(world: &World, action: &str, result: &str) -> i64 {
    world
        .count(&format!(
            "SELECT count(*) FROM olympus.bot_action WHERE action::text = '{action}' AND result = '{result}'"
        ))
        .await
}

async fn audited(world: &World, action: &str, outcome: &str) -> i64 {
    world
        .count(&format!(
            "SELECT count(*) FROM olympus.audit_event WHERE event_name = 'telegram.action.applied' AND payload->>'action' = '{action}' AND payload->>'outcome' = '{outcome}'"
        ))
        .await
}

/// The callback labels of each button row of the replies.
fn label_rows(rows: &[Vec<ReplyButton>]) -> Vec<Vec<String>> {
    rows.iter()
        .map(|row| {
            row.iter()
                .map(|button| match button {
                    ReplyButton::Callback { text, data } => {
                        assert_eq!(data.len(), 32, "{text}");
                        text.clone()
                    }
                    ReplyButton::Url { text, .. } => format!("url:{text}"),
                })
                .collect()
        })
        .collect()
}

fn row(labels: &[&str]) -> Vec<String> {
    labels.iter().map(|label| (*label).to_owned()).collect()
}

#[tokio::test]
async fn run_buttons_by_state() {
    let world = setup().await;
    for (key, status, reason) in [
        ("T-1", "running", None),
        ("T-2", "blocked", Some("paused_by_owner")),
        ("T-3", "blocked", Some("step_rejected")),
        ("T-4", "blocked", Some("rework_limit_reached")),
        ("T-5", "blocked", Some("gate_failed")),
    ] {
        world.run(key, "Title", status, reason).await;
    }
    let replies = world.send("/runs").await;
    let [Reply::Send { buttons, .. }] = replies.as_slice() else {
        panic!("one message: {replies:?}");
    };
    let mut rows = label_rows(buttons);
    rows.sort_by_key(|row| row[0].rsplit(' ').next().map(str::to_owned));
    assert_eq!(
        rows,
        [
            row(&["Pause T-1", "Cancel T-1"]),
            row(&["Resume T-2", "Cancel T-2"]),
            row(&["Retry step T-3", "Cancel T-3"]),
            row(&["Retry step T-4", "Cancel T-4"]),
            row(&["Cancel T-5"]),
        ]
    );
}

/// Claims the pending messages and returns the outbox kind, task key and buttons of each.
async fn claimed_notices(world: &World) -> Vec<(String, String, Vec<Vec<ReplyButton>>)> {
    let (status, body) = world
        .gateway(
            "/api/v1/owner-channel/outbox/claim",
            json!({"limit":20,"lease_ms":30000}),
        )
        .await;
    assert_eq!(status.as_u16(), 200, "{body}");
    let mut notices = Vec::new();
    for message in body["messages"].as_array().expect("messages") {
        let id = message["outbox_id"].as_str().expect("outbox id");
        let stored = world
            .json(&format!("SELECT jsonb_build_object('kind', kind, 'key', payload->>'task_key') FROM olympus.outbox WHERE id = '{id}'"))
            .await
            .remove(0);
        let ops: Vec<Reply> = serde_json::from_value(message["ops"].clone()).expect("ops");
        let [Reply::Send { buttons, .. }] = ops.as_slice() else {
            panic!("one send: {ops:?}");
        };
        notices.push((
            stored["kind"].as_str().unwrap_or_default().to_owned(),
            stored["key"].as_str().unwrap_or_default().to_owned(),
            buttons.clone(),
        ));
    }
    notices
}

fn outbox(world: &World) -> PgOutbox {
    PgOutbox::new(world.db.app.clone(), world.clock.clone())
}

fn buttons_of(
    notices: &[(String, String, Vec<Vec<ReplyButton>>)],
    kind: &str,
    key: &str,
) -> Vec<Vec<String>> {
    let found = notices
        .iter()
        .find(|(k, t, _)| k == kind && t == key)
        .unwrap_or_else(|| panic!("no {kind} of {key} in {notices:?}"));
    label_rows(&found.2)
}

#[tokio::test]
async fn blocked_and_parked_notices_carry_run_buttons() {
    let world = setup_at(at("2027-01-15T10:00:00Z")).await;
    timeless_preferences(&world.db, world.owner).await;
    let rejected = world
        .run("T-1", "Rejected", "blocked", Some("step_rejected"))
        .await;
    world.step(&rejected, "ship", "agent", "rejected").await;
    let parked = world
        .run("T-2", "Parked", "blocked", Some("quota_exhausted"))
        .await;
    world.step(&parked, "ship", "agent", "blocked").await;
    let asking = world.run("T-3", "Asking", "running", None).await;
    world.step(&asking, "ask", "human", "waiting").await;

    within(outbox(&world).project()).await.expect("project");
    let notices = claimed_notices(&world).await;
    let open = row(&["url:Open in Olympus"]);
    assert_eq!(
        buttons_of(&notices, "run_blocked", "T-1"),
        [open.clone(), row(&["Retry step T-1", "Cancel T-1"])]
    );
    assert_eq!(
        buttons_of(&notices, "quota_parked", "T-2"),
        [open.clone(), row(&["Cancel T-2"])]
    );
    assert_eq!(
        buttons_of(&notices, "decision_needed", "T-3"),
        std::slice::from_ref(&open)
    );

    world.clock.advance(Duration::seconds(3_600));
    within(outbox(&world).project()).await.expect("project");
    let notices = claimed_notices(&world).await;
    assert_eq!(
        buttons_of(&notices, "reminder", "T-1"),
        [open, row(&["Retry step T-1", "Cancel T-1"])]
    );
}

#[tokio::test]
async fn resume_button_replies_for_each_outcome() {
    let world = setup().await;
    let build = flow(
        &world,
        "T-1",
        &[("build", "agent"), ("ship", "agent")],
        &[("build", "ship")],
    )
    .await;
    let claim = build.claim().await;
    tap(&world, "Pause T-1").await;
    build.succeed(&claim).await;
    tick(&world);
    assert_says(
        &tap(&world, "Resume T-1").await,
        "Resumed T-1. 1 step(s) ready.",
    );
    assert_eq!(world.run_state(build.run.0).await, running());
    assert_eq!(bot_actions(&world, "resume_run", "applied").await, 1);
    assert_eq!(audited(&world, "resume_run", "applied").await, 1);

    // The resume readied `ship`; it would otherwise be claimed before the next approval.
    let ship = build.claim().await;
    assert_eq!(ship.node_key, "ship", "fixture");
    build.succeed(&ship).await;

    let held = waiting_flow(&world, "T-2").await;
    tap(&world, "Pause T-2").await;
    tick(&world);
    held.reject(&world).await;
    assert_says(
        &tap(&world, "Resume T-2").await,
        "Not resumed: T-2 is held again (step_rejected).",
    );
    assert_eq!(world.run_state(held.run.0).await, blocked("step_rejected"));

    let live = world.run("T-3", "Live", "running", None).await;
    let token = issue(&world, RunId(live.id), BotActionKind::ResumeRun).await;
    let before = state(&world).await;
    assert_says(
        &world.press(&token).await,
        &changed_since(RunStatus::Running),
    );
    assert_eq!(state(&world).await, before);
    assert_eq!(bot_actions(&world, "resume_run", "rejected").await, 1);
    assert_eq!(audited(&world, "resume_run", "already").await, 1);
}

#[tokio::test]
async fn retry_button_reruns_rejected_step() {
    let world = setup().await;
    let flow = rejected_flow(&world, "T-1").await;
    tick(&world);
    assert_says(&tap(&world, "Retry step T-1").await, "Retrying T-1.");
    assert_eq!(world.run_state(flow.run.0).await, running());
    let iterations = world
        .count(&format!(
            "SELECT count(*) FROM olympus.step WHERE run_id = '{}' AND node_key = 'approval'",
            flow.run.0
        ))
        .await;
    assert_eq!(iterations, 2);
    let channels = world
        .json(&format!("SELECT payload->'channel' FROM olympus.execution_history WHERE run_id = '{}' AND event_name = 'workflow.run.rerun_started'", flow.run.0))
        .await;
    assert_eq!(channels, [json!("telegram")]);
    assert_eq!(bot_actions(&world, "rerun_step", "applied").await, 1);
    assert_eq!(audited(&world, "rerun_step", "applied").await, 1);

    // A blocked run without a failed step has nothing to run again.
    let empty = world
        .run("T-2", "Empty", "blocked", Some("step_rejected"))
        .await;
    let token = issue(&world, RunId(empty.id), BotActionKind::RerunStep).await;
    let before = state(&world).await;
    assert_says(
        &world.press(&token).await,
        &changed_since(RunStatus::Blocked),
    );
    assert_eq!(state(&world).await, before);
    assert_eq!(bot_actions(&world, "rerun_step", "rejected").await, 1);
    assert_eq!(audited(&world, "rerun_step", "already").await, 1);
}

#[tokio::test]
async fn run_actions_write_no_signal() {
    let world = setup().await;
    let rejected = rejected_flow(&world, "T-2").await;
    let work = flow(&world, "T-1", &[("a", "agent")], &[]).await;
    // A claimed step keeps the cancelled run in `cancelling`.
    work.claim().await;
    let before = signals(&world).await;

    tap(&world, "Pause T-1").await;
    tick(&world);
    tap(&world, "Resume T-1").await;
    tick(&world);
    tap(&world, "Retry step T-2").await;
    tick(&world);
    let confirm = tap(&world, "Cancel T-1").await;
    world.press(&data(&confirm, "Confirm cancel")).await;

    assert_eq!(signals(&world).await, before);
    assert_eq!(world.run_state(work.run.0).await.0, "cancelling");
    for (action, run, event) in [
        ("pause_run", work.run, "workflow.run.paused"),
        ("resume_run", work.run, "workflow.run.resumed"),
        ("rerun_step", rejected.run, "workflow.run.rerun_started"),
        ("cancel_run", work.run, "workflow.run.cancel_requested"),
    ] {
        assert_eq!(bot_actions(&world, action, "applied").await, 1, "{action}");
        assert_eq!(audited(&world, action, "applied").await, 1, "{action}");
        assert_eq!(history_count(&world, run, event).await, 1, "{action}");
    }
}

#[tokio::test]
async fn portal_resume_then_tap_names_portal() {
    let world = setup().await;
    let flow = flow(&world, "T-1", &[("a", "agent")], &[]).await;
    tap(&world, "Pause T-1").await;
    let replies = world.send("/runs").await;
    let resume = data(&replies, "Resume T-1");

    world.clock.advance(Duration::seconds(60));
    let resumed_at = world.clock.now();
    let session = session_for(&world.db, world.owner, 0).await;
    let (status, body) = world
        .portal(&session, "POST", &flow.resume_uri(), None)
        .await;
    assert_eq!(status.as_u16(), 200, "{body}");
    world.clock.advance(Duration::seconds(60));

    let before = state(&world).await;
    assert_says(
        &world.press(&resume).await,
        &changed_by(RunStatus::Running, "portal", resumed_at),
    );
    assert_eq!(state(&world).await, before);
}

#[tokio::test]
async fn stale_tap_after_engine_change_names_no_one() {
    let world = setup().await;
    let flow = flow(&world, "T-1", &[("a", "agent")], &[]).await;
    tap(&world, "Pause T-1").await;
    let replies = world.send("/runs").await;
    let resume = data(&replies, "Resume T-1");
    tick(&world);
    let session = session_for(&world.db, world.owner, 0).await;
    let (status, body) = world
        .portal(&session, "POST", &flow.resume_uri(), None)
        .await;
    assert_eq!(status.as_u16(), 200, "{body}");

    // The engine fails the step after the owner's resume.
    let claim = flow.claim().await;
    tick(&world);
    let failure = StepResult::Failed {
        class: FailureClass::Permanent,
        message: "failed".into(),
    };
    flow.commit(&claim, failure).await;
    let later = world
        .count(&format!("SELECT count(*) FROM olympus.run r JOIN olympus.execution_history h ON h.run_id = r.id AND h.event_name = 'workflow.run.resumed' WHERE r.id = '{}' AND r.updated_at > h.occurred_at", flow.run.0))
        .await;
    assert_eq!(later, 1, "fixture");

    let found = world.run_state(flow.run.0).await.0.parse().expect("status");
    let before = state(&world).await;
    assert_says(&world.press(&resume).await, &changed_since(found));
    assert_eq!(state(&world).await, before);
}

#[tokio::test]
async fn portal_and_bot_race_one_resume() {
    let mut world = Arc::new(setup().await);
    let flow = flow(&world, "T-1", &[("a", "agent")], &[]).await;
    let session = Arc::new(session_for(&world.db, world.owner, 0).await);
    let uri = flow.resume_uri();
    for round in 1..=50 {
        // Each round starts with a full gateway rate limit; the racers have been joined.
        Arc::get_mut(&mut world)
            .expect("no racer holds the world")
            .fresh_app();
        tick(&world);
        assert_says(&tap(&world, "Pause T-1").await, "Paused T-1.");
        tick(&world);
        let replies = world.send("/runs").await;
        let token = data(&replies, "Resume T-1");
        tick(&world);

        let mut racers = JoinSet::new();
        let bot = world.clone();
        racers.spawn(async move { (Some(texts(&bot.press(&token).await)), 0) });
        let (portal, session, uri) = (world.clone(), session.clone(), uri.clone());
        racers.spawn(async move {
            let (status, _) = portal.portal(&session, "POST", &uri, None).await;
            (None, status.as_u16())
        });
        let mut tapped = Vec::new();
        let mut portal_status = 0;
        for (reply, status) in within(racers.join_all()).await {
            match reply {
                Some(reply) => tapped = reply,
                None => portal_status = status,
            }
        }

        assert_eq!(
            history_count(&world, flow.run, "workflow.run.resumed").await,
            round,
            "round {round}"
        );
        let bot_won = tapped.iter().any(|text| text.starts_with("Resumed T-1."));
        if bot_won {
            assert_eq!(portal_status, 409, "round {round}");
        } else {
            assert_eq!(portal_status, 200, "round {round}");
            assert!(
                tapped.iter().any(|text| text.contains("via portal")),
                "round {round}: {tapped:?}"
            );
        }
    }
}

#[tokio::test]
async fn resolved_message_names_telegram_after_retry() {
    let world = setup().await;
    timeless_preferences(&world.db, world.owner).await;
    rejected_flow(&world, "T-1").await;
    within(outbox(&world).project()).await.expect("project");
    let claim = json!({"limit":20,"lease_ms":30000});
    let uri = "/api/v1/owner-channel/outbox/claim";
    let (status, body) = world.gateway(uri, claim.clone()).await;
    assert_eq!(status.as_u16(), 200, "{body}");
    let [message] = body["messages"].as_array().expect("messages").as_slice() else {
        panic!("one message: {body}");
    };
    let ops: Vec<Reply> = serde_json::from_value(message["ops"].clone()).expect("ops");
    let retry = data(&ops, "Retry step T-1");
    let report = format!(
        "/api/v1/owner-channel/outbox/{}/result",
        message["outbox_id"].as_str().expect("outbox id")
    );
    let (status, body) = world
        .gateway(
            &report,
            json!({"outcome":"delivered","sent":[{"op_index":0,"chat_id":USER,"message_id":700}]}),
        )
        .await;
    assert_eq!(status.as_u16(), 204, "{body}");

    tick(&world);
    assert_says(&world.press(&retry).await, "Retrying T-1.");
    within(outbox(&world).project()).await.expect("project");
    let (status, body) = world.gateway(uri, claim).await;
    assert_eq!(status.as_u16(), 200, "{body}");
    let op = &body["messages"][0]["ops"][0];
    let text = op["text"].as_str().unwrap_or_default();
    assert!(
        text.starts_with("Resolved · T-1\n") && text.contains("\nBy: owner via telegram at "),
        "{body}"
    );
    assert_eq!(op["message_id"], 700);
}

#[tokio::test]
async fn expired_used_stale_run_tokens() {
    let world = setup().await;
    let paused = flow(&world, "T-1", &[("a", "agent")], &[]).await;
    world
        .exec(&format!("UPDATE olympus.run SET status = 'blocked', status_reason = 'paused_by_owner' WHERE id = '{}'", paused.run.0))
        .await;
    let rejected = rejected_flow(&world, "T-2").await;

    for (label, run, done) in [
        ("Resume T-1", paused.run, "Resumed T-1."),
        ("Retry step T-2", rejected.run, "Retrying T-2."),
    ] {
        let replies = world.send("/runs").await;
        let old = data(&replies, label);
        world.clock.advance(Duration::seconds(86_400));
        let before = state(&world).await;
        let expired = CommandReply::Expired {
            status: RunStatus::Blocked,
        };
        assert_says(&world.press(&old).await, &said(&expired));
        assert_eq!(state(&world).await, before, "expired {label}");

        let replies = world.send("/runs").await;
        let old = data(&replies, label);
        world
            .exec(&format!(
                "UPDATE olympus.run SET updated_at = updated_at + interval '1 second' WHERE id = '{}'",
                run.0
            ))
            .await;
        let before = state(&world).await;
        assert_says(&world.press(&old).await, &changed_since(RunStatus::Blocked));
        assert_eq!(state(&world).await, before, "stale {label}");

        tick(&world);
        let replies = world.send("/runs").await;
        let token = data(&replies, label);
        let applied = world.press(&token).await;
        assert!(
            texts(&applied).iter().any(|text| text.starts_with(done)),
            "{applied:?}"
        );
        let before = state(&world).await;
        let used = CommandReply::AlreadyUsed {
            status: RunStatus::Running,
        };
        assert_says(&world.press(&token).await, &said(&used));
        assert_eq!(state(&world).await, before, "used {label}");
    }
}

/// Sends a message that answers another message.
async fn reply_to(world: &World, text: &str) -> Vec<Reply> {
    let update = InboundUpdate {
        reply_to_message_id: Some(PRESSED),
        ..update_message(world.update_id(), USER, USER, text)
    };
    let body = serde_json::to_value(&update).expect("update");
    let (status, value) = world.gateway("/api/v1/owner-channel/updates", body).await;
    assert_eq!(status.as_u16(), 200, "{value}");
    serde_json::from_value(value["replies"].clone()).expect("replies")
}

#[tokio::test]
async fn portal_only_words_and_replies_are_refused() {
    let world = setup().await;
    let run = world.run("T-1", "First", "running", None).await;
    world.step(&run, "ask", "human", "waiting").await;
    let counts = "SELECT jsonb_build_array((SELECT count(*) FROM olympus.signal), (SELECT count(*) FROM olympus.task), (SELECT count(*) FROM olympus.run))";
    let before = world.json(counts).await;
    let open = ReplyButton::Url {
        text: "Open in Olympus".to_owned(),
        url: format!("{ORIGIN}/"),
    };

    let mut answers = Vec::new();
    for word in PORTAL_WORDS {
        answers.push((word, world.send(&format!("/{word}")).await));
    }
    answers.push(("reply", reply_to(&world, "yes, do it").await));

    for (name, replies) in answers {
        let [Reply::Send { text, buttons, .. }] = replies.as_slice() else {
            panic!("{name}: {replies:?}");
        };
        assert_eq!(text, PORTAL_ONLY, "{name}");
        assert_eq!(buttons, &[vec![open.clone()]], "{name}");
        let audit = world
            .count(&format!("SELECT count(*) FROM olympus.audit_event WHERE event_name = 'telegram.command.executed' AND payload->>'command' = '{name}' AND payload->>'outcome' = 'portal_only'"))
            .await;
        assert_eq!(audit, 1, "{name}");
    }
    assert_eq!(world.json(counts).await, before);
}

#[tokio::test]
async fn provenance_route_lists_telegram_actions() {
    let world = setup().await;
    let flow = flow(&world, "T-1", &[("a", "agent")], &[]).await;
    flow.claim().await;
    let quiet = world.run("T-2", "Quiet", "succeeded", None).await;

    let replies = world.send("/runs").await;
    let stale = data(&replies, "Pause T-1");
    let mut times = Vec::new();
    tick(&world);
    times.push(world.clock.now());
    tap(&world, "Pause T-1").await;
    tick(&world);
    // Neither a stale press nor the confirmation request steers the run.
    world.press(&stale).await;
    times.push(world.clock.now());
    tap(&world, "Resume T-1").await;
    tick(&world);
    let confirm = tap(&world, "Cancel T-1").await;
    tick(&world);
    times.push(world.clock.now());
    world.press(&data(&confirm, "Confirm cancel")).await;

    let updates = world
        .json("SELECT payload->'update_id' FROM olympus.audit_event WHERE event_name = 'telegram.action.applied' AND payload->>'outcome' = 'applied' AND payload->>'action' <> 'cancel_run_ask' ORDER BY seq")
        .await;
    assert_eq!(updates.len(), 3, "{updates:?}");

    let owner = session_for(&world.db, world.owner, 0).await;
    let uri =
        |project: String, run: String| format!("/api/v1/projects/{project}/runs/{run}/provenance");
    let own = uri(flow.project.0.to_string(), flow.run.0.to_string());
    let (status, body) = world.portal(&owner, "GET", &own, None).await;
    assert_eq!(status.as_u16(), 200, "{body}");
    assert_eq!(body["steered_from_telegram"], json!(true), "{body}");
    let events = body["events"].as_array().expect("events");
    assert_eq!(events.len(), 3, "{body}");
    for (index, action) in ["pause_run", "resume_run", "cancel_run"]
        .into_iter()
        .enumerate()
    {
        let event = &events[index];
        assert_eq!(
            event,
            &json!({"at":event["at"],"channel":"telegram","action":action,"update_id":updates[index]})
        );
        let happened: DateTime<Utc> = serde_json::from_value(event["at"].clone()).expect("at");
        assert_eq!(happened, times[index], "{action}");
    }

    let project = ProjectId(flow.project.0);
    let granted = insert_observer(&world.db, "granted-sub", &[project]).await;
    let granted = session_for(&world.db, granted, 0).await;
    assert_eq!(
        world.portal(&granted, "GET", &own, None).await,
        (status, body.clone())
    );

    let stranger = insert_observer(&world.db, "stranger-sub", &[]).await;
    let stranger = session_for(&world.db, stranger, 0).await;
    let (status, body) = world.portal(&stranger, "GET", &own, None).await;
    assert_eq!(
        (status.as_u16(), &body["error"]["code"]),
        (404, &json!("project_not_found"))
    );

    let foreign = uri(quiet.project_id.to_string(), flow.run.0.to_string());
    let (status, body) = world.portal(&owner, "GET", &foreign, None).await;
    assert_eq!(
        (status.as_u16(), &body["error"]["code"]),
        (404, &json!("run_not_found"))
    );

    let silent = uri(quiet.project_id.to_string(), quiet.id.to_string());
    let (status, body) = world.portal(&owner, "GET", &silent, None).await;
    assert_eq!(
        (status.as_u16(), body),
        (200, json!({"steered_from_telegram":false,"events":[]}))
    );
}
