//! Execution state that the outbox projects, written as the fixture administrator.

use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use olympus_domain::{domain::actor::Actor, ids::MemberId, owner_channel::BindingState};
use olympus_postgres::workflow::seed::create_project_with_default_workflow;

use crate::{ManualClock, TestDb, fixtures::insert_task, new_id, owner_channel::insert_binding};

/// An active binding confirmed one hour before `now`.
pub async fn bind(db: &TestDb, owner: MemberId, user_and_chat: i64, now: DateTime<Utc>) {
    insert_binding(
        db,
        owner,
        user_and_chat,
        user_and_chat,
        BindingState::Active,
    )
    .await;
    sqlx::query(
        "UPDATE olympus.telegram_binding SET created_at = $1, confirmed_at = $1, updated_at = $1",
    )
    .bind(now - Duration::hours(1))
    .execute(&db.admin)
    .await
    .expect("confirm binding fixture");
}

/// A project whose workflow has the human nodes `ask`, `prod` and `back`.
#[derive(Debug, Clone, Copy)]
pub struct Project {
    pub id: Uuid,
    pub revision: Uuid,
}

#[derive(Debug, Clone)]
pub struct Run {
    pub id: Uuid,
    pub project_id: Uuid,
    pub task_key: String,
    pub title: String,
}

pub async fn project(db: &TestDb, clock: &ManualClock) -> Project {
    let slug = format!("p-{}", new_id().simple());
    let actor = Actor::Owner(MemberId::from_uuid(new_id()));
    let id = create_project_with_default_workflow(&db.app, clock, &slug, &slug, &actor)
        .await
        .expect("seed project");
    let graph = json!({"schema_version":1,"nodes":[
        {"key":"ask","kind":"human","title":"Clarify scope","role":null,"config":{}},
        {"key":"prod","kind":"human","title":"Approve release","role":null,"config":{"approval_scope":"production"}},
        {"key":"back","kind":"human","title":"Roll back","role":null,"config":{"approval_scope":"rollback"}}
    ],"edges":[]});
    let revision = new_id();
    sqlx::query("INSERT INTO olympus.workflow_revision (id,project_id,workflow_key,revision,schema_version,graph,graph_sha256,published_by,published_at) VALUES ($1,$2,'notice_fixture',1,1,$3,decode(repeat('00',32),'hex'),'fixture',now())")
        .bind(revision)
        .bind(id.as_uuid())
        .bind(graph)
        .execute(&db.admin)
        .await
        .expect("seed workflow");
    Project {
        id: id.as_uuid(),
        revision,
    }
}

pub async fn run(
    db: &TestDb,
    project: Project,
    title: &str,
    status: &str,
    reason: Option<&str>,
    at: DateTime<Utc>,
) -> Run {
    let id = new_id();
    let task_key = format!("T-{}", id.simple());
    let task = insert_task(
        db,
        olympus_domain::ids::ProjectId(project.id),
        &task_key,
        title,
    )
    .await;
    sqlx::query("INSERT INTO olympus.run (id,project_id,task_id,task_revision,task_snapshot,workflow_revision_id,source_revision,role_policy,budget,route,semantics_version,status,status_reason,created_by,created_at,updated_at,finished_at) VALUES ($1,$2,$3,1,'{}',$4,repeat('a',40),'{}','{}','{}',1,$5::olympus.run_status,$6,'fixture',$7,$7,CASE WHEN $5 IN ('succeeded','failed','cancelled') THEN $7 END)")
        .bind(id)
        .bind(project.id)
        .bind(task.id.as_uuid())
        .bind(project.revision)
        .bind(status)
        .bind(reason)
        .bind(at)
        .execute(&db.admin)
        .await
        .expect("seed run");
    Run {
        id,
        project_id: project.id,
        task_key,
        title: title.to_owned(),
    }
}

pub async fn step(
    db: &TestDb,
    run: &Run,
    node: &str,
    kind: &str,
    status: &str,
    at: DateTime<Utc>,
) -> Uuid {
    let id = new_id();
    sqlx::query("INSERT INTO olympus.step (id,project_id,run_id,node_key,node_kind,status,wait_started_at,available_at,created_at,updated_at) VALUES ($1,$2,$3,$4,$5::olympus.node_kind,$6::olympus.step_status,CASE WHEN $6 = 'waiting' THEN $7::timestamptz END,$7,$7,$7)")
        .bind(id)
        .bind(run.project_id)
        .bind(run.id)
        .bind(node)
        .bind(kind)
        .bind(status)
        .bind(at)
        .execute(&db.admin)
        .await
        .expect("seed step");
    id
}

pub async fn history(
    db: &TestDb,
    run: &Run,
    step: Option<Uuid>,
    to_status: &str,
    actor: &str,
    payload: Value,
    at: DateTime<Utc>,
) {
    sqlx::query("INSERT INTO olympus.execution_history (id,project_id,run_id,step_id,event_name,schema_version,to_status,actor,payload,occurred_at) VALUES ($1,$2,$3,$4,'fixture.status.changed',1,$5,$6,$7,$8)")
        .bind(new_id())
        .bind(run.project_id)
        .bind(run.id)
        .bind(step)
        .bind(to_status)
        .bind(actor)
        .bind(payload)
        .bind(at)
        .execute(&db.admin)
        .await
        .expect("seed history");
}

/// The owner approves a waiting step.
pub async fn approve(db: &TestDb, run: &Run, step: Uuid, at: DateTime<Utc>) {
    sqlx::query("UPDATE olympus.step SET status = 'succeeded', updated_at = $2, finished_at = $2 WHERE id = $1")
        .bind(step)
        .bind(at)
        .execute(&db.admin)
        .await
        .expect("approve step fixture");
    let actor = format!("owner:{}", new_id());
    history(db, run, Some(step), "succeeded", &actor, json!({}), at).await;
}

/// A failed CI check: a `ci` step with its attempt and receipt. `note` goes into the receipt
/// detail and into a finding.
pub async fn failed_ci(db: &TestDb, run: &Run, note: &str, at: DateTime<Utc>) -> Uuid {
    let step = step(db, run, "ci", "operation", "succeeded", at).await;
    let attempt = new_id();
    sqlx::query("INSERT INTO olympus.attempt (id,project_id,run_id,step_id,attempt_no,iteration,fencing_token,worker_id,status,started_at,finished_at) VALUES ($1,$2,$3,$4,1,0,1,'fixture','succeeded',$5,$5)")
        .bind(attempt)
        .bind(run.project_id)
        .bind(run.id)
        .bind(step)
        .bind(at)
        .execute(&db.admin)
        .await
        .expect("seed attempt");
    sqlx::query("INSERT INTO olympus.step_receipt (id,project_id,run_id,step_id,attempt_id,fencing_token,outcome,detail,recorded_at) VALUES ($1,$2,$3,$4,$5,1,'succeeded',$6,$7)")
        .bind(new_id())
        .bind(run.project_id)
        .bind(run.id)
        .bind(step)
        .bind(attempt)
        .bind(json!({"ci_conclusion": "failure", "note": note}))
        .bind(at)
        .execute(&db.admin)
        .await
        .expect("seed receipt");
    sqlx::query("INSERT INTO olympus.finding (id,project_id,run_id,step_id,kind,severity,summary,detail,created_at) SELECT $1,$2,$3,$4,'fixture',(enum_range(NULL::olympus.finding_severity))[1],'fixture',$5,$6")
        .bind(new_id())
        .bind(run.project_id)
        .bind(run.id)
        .bind(step)
        .bind(json!({"note": note}))
        .bind(at)
        .execute(&db.admin)
        .await
        .expect("seed finding");
    step
}

pub async fn pull_request(
    db: &TestDb,
    run: &Run,
    number: i32,
    url: &str,
    at: DateTime<Utc>,
) -> Uuid {
    let id = new_id();
    sqlx::query("INSERT INTO olympus.pull_request (id,project_id,run_id,role,repository,number,url,head_ref,base_ref,head_sha,state,check_state,review_state,flagged_paths,flagged_head_sha,provider_updated_at,created_at,updated_at) VALUES ($1,$2,$3,'developer','acme/app',$4,$5,'olympus/fixture','main',repeat('a',40),'open','none','none','{}',repeat('a',40),$6,$6,$6)")
        .bind(id)
        .bind(run.project_id)
        .bind(run.id)
        .bind(number)
        .bind(url)
        .bind(at)
        .execute(&db.admin)
        .await
        .expect("seed pull request");
    id
}

pub async fn retry_timer(db: &TestDb, run: &Run, step: Uuid, due: DateTime<Utc>) {
    sqlx::query("INSERT INTO olympus.timer (id,project_id,run_id,step_id,kind,due_at,created_at) VALUES ($1,$2,$3,$4,'retry',$5,$5)")
        .bind(new_id())
        .bind(run.project_id)
        .bind(run.id)
        .bind(step)
        .bind(due)
        .execute(&db.admin)
        .await
        .expect("seed timer");
}
