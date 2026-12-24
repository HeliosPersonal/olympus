//! Fixtures for the decision inbox cases: seeded projects, runs, steps, timers and the list query.

use chrono::{DateTime, TimeZone, Utc};
use olympus_app::inbox::{DecisionInbox, InboxFilter, InboxPage};
use olympus_app::reads::ProjectScope;
use olympus_domain::domain::actor::Actor;
use olympus_domain::ids::{MemberId, ProjectId, RunId, StepId};
use olympus_domain::inbox::{InboxItem, InboxKind};
use olympus_platform::clock::SystemClock;
use olympus_postgres::inbox::PgInbox;
use olympus_postgres::workflow::seed::create_project_with_default_workflow;
use olympus_testkit::fixtures::{TaskRow, insert_task};
use olympus_testkit::{TestDb, new_id};
use serde_json::json;
use uuid::Uuid;

pub fn at(hour: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 24, hour, 0, 0).unwrap()
}

pub fn owner() -> Actor {
    Actor::Owner(MemberId::from_uuid(new_id()))
}

pub fn all() -> InboxFilter {
    InboxFilter {
        kinds: Vec::new(),
        project_id: None,
        limit: 100,
    }
}

pub async fn project(db: &TestDb, slug: &str) -> ProjectId {
    create_project_with_default_workflow(&db.app, &SystemClock, slug, slug, &owner())
        .await
        .expect("seed project")
}

pub async fn default_revision(db: &TestDb, project: ProjectId) -> Uuid {
    sqlx::query_scalar(
        "SELECT id FROM olympus.workflow_revision WHERE project_id = $1 AND workflow_key = 'default'",
    )
    .bind(project.as_uuid())
    .fetch_one(&db.admin)
    .await
    .expect("default revision")
}

/// Two human nodes: `ask` (no scope) and `back` (rollback scope).
pub async fn custom_revision(db: &TestDb, project: ProjectId) -> Uuid {
    let graph = json!({"schema_version":1,"nodes":[
        {"key":"ask","kind":"human","title":"Clarify scope","role":null,"config":{}},
        {"key":"back","kind":"human","title":"Roll back","role":null,"config":{"approval_scope":"rollback"}}
    ],"edges":[]});
    let id = new_id();
    sqlx::query("INSERT INTO olympus.workflow_revision (id,project_id,workflow_key,revision,schema_version,graph,graph_sha256,published_by,published_at) VALUES ($1,$2,'inbox_fixture',1,1,$3,decode(repeat('00',32),'hex'),'fixture',now())")
        .bind(id)
        .bind(project.as_uuid())
        .bind(graph)
        .execute(&db.admin)
        .await
        .expect("custom revision");
    id
}

/// A run with its own task. The task key is derived from the run id.
pub async fn insert_run(
    db: &TestDb,
    id: Uuid,
    project: ProjectId,
    revision: Uuid,
    status: &str,
    reason: Option<&str>,
    at: DateTime<Utc>,
) -> (RunId, TaskRow) {
    let key = format!("T-{}", &id.simple().to_string()[..8]);
    let task = insert_task(db, project, &key, &format!("Task {key}")).await;
    sqlx::query("INSERT INTO olympus.run (id,project_id,task_id,task_revision,task_snapshot,workflow_revision_id,source_revision,role_policy,budget,route,semantics_version,status,status_reason,created_by,created_at,updated_at) VALUES ($1,$2,$3,1,'{}',$4,repeat('a',40),'{}','{}','{}',1,$5::olympus.run_status,$6,'fixture',$7,$7)")
        .bind(id)
        .bind(project.as_uuid())
        .bind(task.id.as_uuid())
        .bind(revision)
        .bind(status)
        .bind(reason)
        .bind(at)
        .execute(&db.admin)
        .await
        .expect("insert run");
    (RunId::from_uuid(id), task)
}

#[derive(Clone, Copy)]
pub struct Step {
    pub node: &'static str,
    pub kind: &'static str,
    pub status: &'static str,
    pub reason: Option<&'static str>,
    pub wait: Option<DateTime<Utc>>,
    pub at: DateTime<Utc>,
}

/// A waiting human node that started waiting at `since`.
pub fn waiting(node: &'static str, since: DateTime<Utc>) -> Step {
    Step {
        node,
        kind: "human",
        status: "waiting",
        reason: None,
        wait: Some(since),
        at: since,
    }
}

/// The agent node `developer` in the given status.
pub fn developer(status: &'static str, reason: Option<&'static str>, at: DateTime<Utc>) -> Step {
    Step {
        node: "developer",
        kind: "agent",
        status,
        reason,
        wait: None,
        at,
    }
}

pub async fn insert_step(db: &TestDb, project: ProjectId, run: RunId, step: Step) -> StepId {
    let id = new_id();
    sqlx::query("INSERT INTO olympus.step (id,project_id,run_id,node_key,node_kind,status,status_reason,wait_started_at,available_at,created_at,updated_at) VALUES ($1,$2,$3,$4,$5::olympus.node_kind,$6::olympus.step_status,$7,$8,$9,$9,$9)")
        .bind(id)
        .bind(project.as_uuid())
        .bind(run.as_uuid())
        .bind(step.node)
        .bind(step.kind)
        .bind(step.status)
        .bind(step.reason)
        .bind(step.wait)
        .bind(step.at)
        .execute(&db.admin)
        .await
        .expect("insert step");
    StepId::from_uuid(id)
}

pub async fn insert_retry_timer(
    db: &TestDb,
    project: ProjectId,
    run: RunId,
    step: StepId,
    due: DateTime<Utc>,
) {
    sqlx::query("INSERT INTO olympus.timer (id,project_id,run_id,step_id,kind,due_at,created_at) VALUES ($1,$2,$3,$4,'retry',$5,$5)")
        .bind(new_id())
        .bind(project.as_uuid())
        .bind(run.as_uuid())
        .bind(step.as_uuid())
        .bind(due)
        .execute(&db.admin)
        .await
        .expect("insert retry timer");
}

/// A run blocked on `quota_exhausted` with its `developer` step, optionally with a retry timer.
pub async fn quota_run(
    db: &TestDb,
    project: ProjectId,
    revision: Uuid,
    since: DateTime<Utc>,
    due: Option<DateTime<Utc>>,
) -> (RunId, StepId) {
    let (run, _) = insert_run(
        db,
        new_id(),
        project,
        revision,
        "blocked",
        Some("quota_exhausted"),
        since,
    )
    .await;
    let step = insert_step(
        db,
        project,
        run,
        developer("blocked", Some("quota_exhausted"), since),
    )
    .await;
    if let Some(due) = due {
        insert_retry_timer(db, project, run, step, due).await;
    }
    (run, step)
}

pub async fn list_all(db: &TestDb) -> InboxPage {
    PgInbox::new(db.app.clone())
        .list(&ProjectScope::All, &all())
        .await
        .expect("list the inbox")
}

pub fn node<'a>(page: &'a InboxPage, key: &str) -> &'a InboxItem {
    page.items
        .iter()
        .find(|item| item.node_key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("no item for node {key}"))
}

pub fn of_run(page: &InboxPage, run: RunId) -> &InboxItem {
    page.items
        .iter()
        .find(|item| item.run_id == run)
        .unwrap_or_else(|| panic!("no item for run {run:?}"))
}

/// A run blocked on `paused_by_owner` with no steps.
pub async fn paused_run(db: &TestDb, id: Uuid, project: ProjectId, hour: u32) -> RunId {
    let revision = default_revision(db, project).await;
    insert_run(
        db,
        id,
        project,
        revision,
        "blocked",
        Some("paused_by_owner"),
        at(hour),
    )
    .await
    .0
}

pub fn filter(kinds: Vec<InboxKind>, project_id: Option<ProjectId>, limit: i64) -> InboxFilter {
    InboxFilter {
        kinds,
        project_id,
        limit,
    }
}
