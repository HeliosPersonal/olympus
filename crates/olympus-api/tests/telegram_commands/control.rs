//! `/pause`, `/resume`, the run buttons and the portal's resume.

use chrono::Duration;
use olympus_app::execution::{Claim, Housekeeping, StepEngine, WorkQueue};
use olympus_domain::{
    clock::Clock,
    domain::actor::Actor,
    domain::status::RunStatus,
    ids::{ProjectId, RunId},
    owner_channel::{CommandReply, Locale, render_command},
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
    workflow::{
        revisions::publish_revision,
        signals::{NewSignal, SignalKind, record_signal},
        start_run::{RequestKey, StartRunCommand, start_run_with_policy},
    },
};
use olympus_testkit::{
    fixtures,
    owner_channel::{insert_observer, session_for},
    telegram::seed,
};
use serde_json::{Value, json};

use crate::support::*;

const PAUSED_ALL: &str = "All work paused. New agent Jobs are not started; running steps finish.";

/// One running run of the task `T-1` on a graph of its own, driven through the engine.
struct Flow {
    project: ProjectId,
    run: RunId,
    engine: PgExecution,
}

async fn flow(world: &World, nodes: &[(&str, &str)], edges: &[(&str, &str)]) -> Flow {
    let db = &world.db;
    let project = fixtures::insert_project(db, "flow").await;
    let task = fixtures::insert_task(db, project, "T-1", "Task").await;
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
        request_key: RequestKey::try_from("flow").expect("key"),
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
    let policy = SemanticsPolicy::release();
    let run = within(start_run_with_policy(
        &db.app,
        world.clock.as_ref(),
        command,
        &policy,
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
    async fn claim(&self) -> Option<Claim> {
        within(self.engine.claim_next("worker", &ClaimConfig::default()))
            .await
            .expect("claim")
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

    async fn step_state(&self, world: &World, node: &str) -> String {
        let sql = format!(
            "SELECT to_jsonb(status::text) FROM olympus.step WHERE run_id = '{}' AND node_key = '{node}'",
            self.run.0
        );
        world.json(&sql).await[0]
            .as_str()
            .expect("status")
            .to_owned()
    }

    async fn resume(&self, world: &World) -> (u16, Value) {
        let session = session_for(&world.db, world.owner, 0).await;
        let uri = format!(
            "/api/v1/projects/{}/runs/{}/resume",
            self.project.0, self.run.0
        );
        let (status, body) = world.portal(&session, "POST", &uri, None).await;
        (status.as_u16(), body)
    }
}

/// Presses `Pause T-1` of a fresh `/runs` list.
async fn pause_t1(world: &World) {
    let replies = world.send("/runs").await;
    assert_says(
        &world.press(&data(&replies, "Pause T-1")).await,
        "Paused T-1.",
    );
}

fn paused() -> (String, Option<String>) {
    ("blocked".to_owned(), Some("paused_by_owner".to_owned()))
}

fn failed(class: FailureClass) -> StepResult {
    StepResult::Failed {
        class,
        message: "failed".into(),
    }
}

async fn cap_changes(world: &World) -> i64 {
    world
        .count("SELECT count(*) FROM olympus.audit_event WHERE event_name = 'capacity.agent_jobs.changed'")
        .await
}

#[tokio::test]
async fn pause_sets_cap_zero_and_resume_restores() {
    let world = setup().await;
    world.set_cap(6).await;
    assert_eq!(world.ask("/pause").await, PAUSED_ALL);
    assert_eq!(world.cap().await, 0);
    assert_eq!(
        world.ask("/resume").await,
        "Work resumed. Job cap restored to 6."
    );
    assert_eq!(world.cap().await, 6);
    assert_eq!(cap_changes(&world).await, 2);
}

#[tokio::test]
async fn pause_during_active_claims() {
    let world = setup().await;
    world.set_cap(6).await;
    let flow = flow(&world, &[("a", "agent"), ("b", "agent")], &[]).await;
    let claim = flow.claim().await.expect("first claim");
    assert_eq!(world.ask("/pause").await, PAUSED_ALL);
    assert!(flow.claim().await.is_none(), "no agent claim at cap 0");
    flow.commit(&claim, StepResult::Succeeded).await;
    assert_eq!(flow.step_state(&world, &claim.node_key).await, "succeeded");
}

#[tokio::test]
async fn pause_twice_and_resume_without_pause_are_noops() {
    let world = setup().await;
    world.set_cap(6).await;
    assert_eq!(
        world.ask("/resume").await,
        "Not paused from Telegram. Job cap is 6."
    );
    assert_eq!(cap_changes(&world).await, 0);
    world.send("/pause").await;
    assert_eq!(world.ask("/pause").await, "Already paused.");
    assert_eq!(cap_changes(&world).await, 1);
    world.send("/resume").await;
    assert_eq!(world.cap().await, 6);
}

#[tokio::test]
async fn pause_again_recovers_a_nonzero_cap() {
    let world = setup().await;
    world.set_cap(6).await;
    world.send("/pause").await;
    // An administrator, or a crash between the two writes, leaves the row active and the cap open.
    world.set_cap(4).await;
    assert_eq!(world.ask("/pause").await, PAUSED_ALL);
    assert_eq!(world.cap().await, 0);
    assert_eq!(
        world.ask("/resume").await,
        "Work resumed. Job cap restored to 4."
    );
}

#[tokio::test]
async fn cap_already_zero_is_not_overwritten() {
    let world = setup().await;
    world.set_cap(0).await;
    assert_eq!(world.ask("/pause").await, "The Job cap is already 0.");
    assert_eq!(
        world.ask("/resume").await,
        "Not paused from Telegram. Job cap is 0."
    );
    assert_eq!(
        world
            .count("SELECT count(*) FROM olympus.owner_pause")
            .await,
        0
    );
}

#[tokio::test]
async fn pause_run_with_one_tap() {
    let world = setup().await;
    let run = world.run("T-1", "First", "running", None).await;
    world.step(&run, "developer", "agent", "ready").await;
    pause_t1(&world).await;
    assert_eq!(world.run_state(run.id).await, paused());
    let history = world
        .json(&format!("SELECT jsonb_build_object('cause', cause, 'payload', payload) FROM olympus.execution_history WHERE run_id = '{}' AND event_name = 'workflow.run.paused'", run.id))
        .await;
    assert_eq!(
        history,
        [json!({"cause":"paused_by_owner","payload":{"schema_version":1,"channel":"telegram"}})]
    );
}

#[tokio::test]
async fn portal_resume_readies_steps_committed_during_pause() {
    let world = setup().await;
    let flow = flow(
        &world,
        &[("build", "agent"), ("ship", "agent")],
        &[("build", "ship")],
    )
    .await;
    let build = flow.claim().await.expect("claim");
    pause_t1(&world).await;
    flow.commit(&build, StepResult::Succeeded).await;
    assert_eq!(flow.step_state(&world, "ship").await, "pending");

    let (status, body) = flow.resume(&world).await;
    assert_eq!(
        (status, body),
        (
            200,
            json!({"outcome":"resumed","run_status":"running","reason":null})
        )
    );
    assert_eq!(flow.step_state(&world, "ship").await, "ready");
    let (status, body) = flow.resume(&world).await;
    assert_eq!(
        (status, &body["error"]["code"]),
        (409, &json!("run_not_paused"))
    );

    let session = session_for(&world.db, world.owner, 0).await;
    let uri = format!(
        "/api/v1/projects/{}/runs/{}/resume",
        world.project().await.id,
        flow.run.0
    );
    let (status, body) = world.portal(&session, "POST", &uri, None).await;
    assert_eq!(
        (status.as_u16(), &body["error"]["code"]),
        (404, &json!("run_not_found"))
    );
}

#[tokio::test]
async fn resume_with_rejected_step_holds_again() {
    let world = setup().await;
    let flow = flow(
        &world,
        &[("approval", "human"), ("ship", "operation")],
        &[("approval", "ship")],
    )
    .await;
    let approval = flow.claim().await.expect("claim");
    within(flow.engine.begin_wait(&approval))
        .await
        .expect("wait");
    let replies = world.send("/runs").await;
    world.press(&data(&replies, "Pause T-1")).await;
    let signal = NewSignal {
        project_id: flow.project,
        run_id: flow.run,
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

    let (status, body) = flow.resume(&world).await;
    assert_eq!(
        (status, body),
        (
            200,
            json!({"outcome":"held_again","run_status":"blocked","reason":"step_rejected"})
        )
    );
}

#[tokio::test]
async fn transient_failure_during_pause_is_retried() {
    let world = setup().await;
    let flow = flow(&world, &[("a", "agent")], &[]).await;
    let claim = flow.claim().await.expect("claim");
    pause_t1(&world).await;
    flow.commit(&claim, failed(FailureClass::Transient)).await;
    assert_eq!(flow.step_state(&world, "a").await, "ready");
    assert_eq!(world.run_state(flow.run.0).await, paused());
    world.clock.advance(Duration::seconds(5));
    assert!(flow.claim().await.is_none(), "a paused run is not claimed");
    assert_eq!(flow.resume(&world).await.0, 200);
    assert!(flow.claim().await.is_some());
}

#[tokio::test]
async fn quota_timer_keeps_owner_pause() {
    let world = setup().await;
    let flow = flow(&world, &[("a", "agent")], &[]).await;
    let claim = flow.claim().await.expect("claim");
    pause_t1(&world).await;
    flow.commit(&claim, failed(FailureClass::QuotaExhausted))
        .await;
    assert_eq!(world.run_state(flow.run.0).await, paused());
    world.clock.advance(Duration::seconds(901));
    within(flow.engine.fire_due_timers(10))
        .await
        .expect("timers");
    assert_eq!(world.run_state(flow.run.0).await, paused());
}

#[tokio::test]
async fn portal_resume_all() {
    let world = setup().await;
    world.set_cap(6).await;
    world.send("/pause").await;
    let session = session_for(&world.db, world.owner, 0).await;
    let (status, body) = world
        .portal(&session, "GET", "/api/v1/owner-channel/pause", None)
        .await;
    assert_eq!(status.as_u16(), 200, "{body}");
    assert_eq!((&body["paused"], &body["cap"]), (&json!(true), &json!(0)));
    assert!(body["paused_at"].is_string(), "{body}");

    for outcome in ["resumed", "not_paused"] {
        let (status, body) = world
            .portal(&session, "POST", "/api/v1/owner-channel/resume", None)
            .await;
        assert_eq!(
            (status.as_u16(), body),
            (200, json!({"outcome":outcome,"cap":6}))
        );
    }
    assert_eq!(world.cap().await, 6);
}

#[tokio::test]
async fn observer_cannot_resume() {
    let world = setup().await;
    world.set_cap(6).await;
    let run = world
        .run("T-1", "First", "blocked", Some("paused_by_owner"))
        .await;
    world.send("/pause").await;
    let observer = insert_observer(&world.db, "observer-sub", &[ProjectId(run.project_id)]).await;
    let session = session_for(&world.db, observer, 0).await;
    let one = format!("/api/v1/projects/{}/runs/{}/resume", run.project_id, run.id);
    for uri in [one.as_str(), "/api/v1/owner-channel/resume"] {
        let (status, body) = world.portal(&session, "POST", uri, None).await;
        assert_eq!(
            (status.as_u16(), &body["error"]["code"]),
            (403, &json!("forbidden")),
            "{uri}"
        );
    }
    assert_eq!(world.cap().await, 0);
    assert_eq!(world.run_state(run.id).await, paused());
}

/// An agent step that a worker holds, so that a cancellation has to wait for it.
async fn claimed_step(world: &World, run: &seed::Run) {
    let step = world.step(run, "developer", "agent", "ready").await;
    world
        .exec(&format!("UPDATE olympus.step SET status = 'claimed', lease_owner = 'fixture', lease_expires_at = now() + interval '1 hour' WHERE id = '{step}'"))
        .await;
}

#[tokio::test]
async fn pause_and_cancel_write_no_signal() {
    let world = setup().await;
    let run = world.run("T-1", "First", "running", None).await;
    claimed_step(&world, &run).await;
    pause_t1(&world).await;
    let replies = world.send("/runs").await;
    let confirm = world.press(&data(&replies, "Cancel T-1")).await;
    world.press(&data(&confirm, "Confirm cancel")).await;
    assert_eq!(world.run_state(run.id).await.0, "cancelling");
    assert_eq!(world.count("SELECT count(*) FROM olympus.signal").await, 0);
}

#[tokio::test]
async fn cancel_needs_confirmation() {
    let world = setup().await;
    let run = world.run("T-1", "First", "running", None).await;
    claimed_step(&world, &run).await;
    let replies = world.send("/runs").await;
    let ask = data(&replies, "Cancel T-1");
    let confirm = world.press(&ask).await;
    assert_says(&confirm, "Cancel T-1? Completed results are kept.");
    data(&confirm, "Keep running");
    assert_eq!(world.run_state(run.id).await.0, "running");

    world.clock.advance(Duration::seconds(60));
    let expired = world.press(&data(&confirm, "Confirm cancel")).await;
    let text = render_command(
        &CommandReply::Expired {
            status: RunStatus::Running,
        },
        Locale::En,
    );
    assert_says(&expired, &text);
    assert_eq!(world.run_state(run.id).await.0, "running");

    let replies = world.send("/runs").await;
    let confirm = world.press(&data(&replies, "Cancel T-1")).await;
    world.clock.advance(Duration::seconds(59));
    let done = world.press(&data(&confirm, "Confirm cancel")).await;
    assert_says(&done, "Cancelling T-1. Completed results are kept.");
    assert_eq!(world.run_state(run.id).await.0, "cancelling");
}

async fn evidence(world: &World, table: &str) -> Vec<Value> {
    world
        .json(&format!(
            "SELECT to_jsonb(t) FROM olympus.{table} t ORDER BY id"
        ))
        .await
}

#[tokio::test]
async fn cancel_preserves_completed_evidence() {
    let world = setup().await;
    let run = world.run("T-1", "First", "running", None).await;
    claimed_step(&world, &run).await;
    let now = world.clock.now();
    let step = seed::failed_ci(&world.db, &run, "kept", now).await;
    world
        .exec(&format!("INSERT INTO olympus.approval (id,project_id,run_id,step_id,node_key,decision,subject,decided_by,decided_at) VALUES (gen_random_uuid(),'{}','{}','{step}','ci','approved','{{}}','fixture',now())", run.project_id, run.id))
        .await;
    seed::history(
        &world.db,
        &run,
        Some(step),
        "succeeded",
        "system",
        json!({}),
        now,
    )
    .await;
    let tables = ["step_receipt", "finding", "approval", "execution_history"];
    let mut before = Vec::new();
    for table in tables {
        before.push(evidence(&world, table).await);
    }

    let replies = world.send("/runs").await;
    let confirm = world.press(&data(&replies, "Cancel T-1")).await;
    world.press(&data(&confirm, "Confirm cancel")).await;
    assert_eq!(world.run_state(run.id).await.0, "cancelling");

    for (table, rows) in tables.into_iter().zip(before) {
        assert!(!rows.is_empty(), "{table}");
        let after = evidence(&world, table).await;
        assert!(
            rows.iter().all(|row| after.contains(row)),
            "{table}: {after:?}"
        );
    }
}
