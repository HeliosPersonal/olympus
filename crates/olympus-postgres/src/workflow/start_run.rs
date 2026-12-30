use super::{
    graph::WorkflowGraph,
    semantics::{SemanticsPolicy, SemanticsVersion},
};
use crate::{
    clock::Clock,
    domain::status::{RunStatus, StepStatus},
    ids::{RunId, StepId, TaskId, WorkflowRevisionId, new_id},
    tasks::live_run,
};
use olympus_app::worktrees::mirror::RepositoryMirror;
use olympus_domain::tasks::TaskLifecycle;
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool, Row};

pub use olympus_app::runs::{FieldError, RunView, StartRunCommand, StartRunOutput, StepView};
pub use olympus_domain::workflow::request_key::RequestKey;
#[derive(Debug, thiserror::Error)]
pub enum StartRunError {
    #[error("validation")]
    Validation(Vec<FieldError>),
    #[error("task not found")]
    TaskNotFound,
    #[error("workflow not found")]
    WorkflowNotFound,
    #[error("stale task revision")]
    StaleTaskRevision { current: i32 },
    #[error("stale workflow revision")]
    StaleWorkflowRevision { current: i32 },
    #[error("key conflict")]
    KeyConflict,
    #[error("task cancelled")]
    TaskCancelled,
    #[error("a run of the task is live")]
    RunActive { run_id: RunId },
    /// Only an explicit task start refuses a state.
    #[error("invalid state: {0}")]
    InvalidState(&'static str),
    #[error("source revision unavailable")]
    SourceUnavailable,
    #[error("source revision differs from the current mirror head")]
    SourceMismatch,
    #[error("injected")]
    Injected,
    #[error("database: {0}")]
    Database(#[from] sqlx::Error),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InternalFailpoint {
    AfterRunInsert,
    AfterStepInsert,
    BeforeCommit,
}
pub async fn start_run(
    pool: &PgPool,
    clock: &dyn Clock,
    cmd: StartRunCommand,
) -> Result<StartRunOutput, StartRunError> {
    start_run_with_policy(pool, clock, cmd, &SemanticsPolicy::release()).await
}
/// Starts a run pinned to `policy.current`.
pub async fn start_run_with_policy(
    pool: &PgPool,
    clock: &dyn Clock,
    cmd: StartRunCommand,
    policy: &SemanticsPolicy,
) -> Result<StartRunOutput, StartRunError> {
    execute(pool, clock, cmd, policy.current, None, None).await
}
pub(crate) async fn start_run_with_mirror(
    pool: &PgPool,
    clock: &dyn Clock,
    cmd: StartRunCommand,
    mirror: &dyn RepositoryMirror,
) -> Result<StartRunOutput, StartRunError> {
    execute(
        pool,
        clock,
        cmd,
        SemanticsPolicy::release().current,
        None,
        Some(mirror),
    )
    .await
}
#[cfg(any(test, feature = "testing"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failpoint {
    AfterRunInsert,
    AfterStepInsert,
    BeforeCommit,
}
#[cfg(any(test, feature = "testing"))]
pub async fn start_run_with_failpoint(
    pool: &PgPool,
    clock: &dyn Clock,
    cmd: StartRunCommand,
    at: Failpoint,
) -> Result<StartRunOutput, StartRunError> {
    execute(
        pool,
        clock,
        cmd,
        SemanticsPolicy::release().current,
        Some(match at {
            Failpoint::AfterRunInsert => InternalFailpoint::AfterRunInsert,
            Failpoint::AfterStepInsert => InternalFailpoint::AfterStepInsert,
            Failpoint::BeforeCommit => InternalFailpoint::BeforeCommit,
        }),
        None,
    )
    .await
}
/// Which lifecycle rules the locked task must pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LifecycleCheck {
    /// `POST /runs`: only a cancelled task or a live run refuses.
    None,
    /// An explicit task start.
    Start,
}
async fn execute(
    pool: &PgPool,
    clock: &dyn Clock,
    c: StartRunCommand,
    version: SemanticsVersion,
    fail: Option<InternalFailpoint>,
    mirror: Option<&dyn RepositoryMirror>,
) -> Result<StartRunOutput, StartRunError> {
    validate(&c)?;
    let mut tx = pool.begin().await?;
    let out = insert_run(
        &mut tx,
        clock,
        c,
        version,
        LifecycleCheck::None,
        fail,
        mirror,
    )
    .await?;
    if !out.replayed {
        tx.commit().await?;
    }
    Ok(out)
}
pub(crate) fn validate(c: &StartRunCommand) -> Result<(), StartRunError> {
    let mut errors = Vec::new();
    let mut check = |ok: bool, field: &str| {
        if !ok {
            errors.push(FieldError {
                field: field.into(),
                reason: "invalid value".into(),
            })
        }
    };
    check(
        c.source_revision.len() == 40
            && c.source_revision
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "source_revision",
    );
    check(c.expected_task_revision >= 1, "expected_task_revision");
    check(
        (60000..=604800000).contains(&c.budget.max_wall_clock_ms),
        "budget.max_wall_clock_ms",
    );
    check(
        (1..=10).contains(&c.budget.max_attempts_per_step),
        "budget.max_attempts_per_step",
    );
    check(c.budget.schema_version == 1, "budget.schema_version");
    check(
        c.role_policy.schema_version == 1,
        "role_policy.schema_version",
    );
    check(c.route.schema_version == 1, "route.schema_version");
    if !errors.is_empty() {
        return Err(StartRunError::Validation(errors));
    }
    Ok(())
}
async fn check_start(
    conn: &mut PgConnection,
    task: TaskId,
    lifecycle: TaskLifecycle,
) -> Result<(), StartRunError> {
    if lifecycle == TaskLifecycle::Cancelled {
        return Err(StartRunError::TaskCancelled);
    }
    if lifecycle == TaskLifecycle::Draft {
        return Err(StartRunError::InvalidState("draft"));
    }
    let latest: Option<String> = sqlx::query_scalar("SELECT status::text FROM olympus.run WHERE task_id=$1 ORDER BY created_at DESC, id DESC LIMIT 1").bind(task.as_uuid()).fetch_optional(&mut *conn).await?;
    if matches!(latest.as_deref(), Some("failed" | "succeeded")) {
        return Err(StartRunError::InvalidState("run_finished"));
    }
    refuse_live_run(conn, task).await
}
async fn refuse_live_run(conn: &mut PgConnection, task: TaskId) -> Result<(), StartRunError> {
    match live_run(conn, task).await? {
        Some(run_id) => Err(StartRunError::RunActive { run_id }),
        None => Ok(()),
    }
}
/// Replays `c.request_key` or inserts the run, its steps, history and request key. The caller
/// has validated `c`, owns the transaction and commits it unless the output is a replay.
pub(crate) async fn insert_run(
    conn: &mut PgConnection,
    clock: &dyn Clock,
    mut c: StartRunCommand,
    version: SemanticsVersion,
    check: LifecycleCheck,
    fail: Option<InternalFailpoint>,
    mirror: Option<&dyn RepositoryMirror>,
) -> Result<StartRunOutput, StartRunError> {
    let request = serde_json::json!({"project_id":c.project_id,"task_id":c.task_id,"expected_task_revision":c.expected_task_revision,"workflow_key":c.workflow_key,"expected_workflow_revision":c.expected_workflow_revision,"source_revision":c.source_revision,"role_policy":c.role_policy,"budget":c.budget,"route":c.route});
    let hash = Sha256::digest(
        serde_json::to_vec(&request).expect("serializing a known JSON value succeeds"),
    )
    .to_vec();
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(format!(
            "{}:run.start:{}",
            c.project_id,
            c.request_key.as_str()
        ))
        .execute(&mut *conn)
        .await?;
    if let Some(row)=sqlx::query("SELECT request_hash,response FROM olympus.request_key WHERE project_id=$1 AND scope='run.start' AND key=$2").bind(c.project_id.as_uuid()).bind(c.request_key.as_str()).fetch_optional(&mut *conn).await? { let old:Vec<u8>=row.try_get("request_hash")?; if old!=hash{return Err(StartRunError::KeyConflict)} let v:serde_json::Value=row.try_get("response")?; let mut out:StartRunOutput=serde_json::from_value(v).map_err(|e|sqlx::Error::Decode(Box::new(e)))?; out.replayed=true; return Ok(out) }
    if let Some(mirror) = mirror {
        let binding: Option<(String, String)> =
            sqlx::query_as("SELECT p.slug,r.repository FROM olympus.project p JOIN olympus.project_repository r ON r.project_id=p.id WHERE p.id=$1 FOR SHARE OF r")
                .bind(c.project_id.as_uuid())
                .fetch_optional(&mut *conn)
                .await?;
        let (slug, repository) = binding.ok_or(StartRunError::SourceUnavailable)?;
        let head = mirror
            .default_head_for_repository(&slug, &repository)
            .await
            .map_err(|_| StartRunError::SourceUnavailable)?
            .ok_or(StartRunError::SourceUnavailable)?;
        if head.sha != c.source_revision {
            return Err(StartRunError::SourceMismatch);
        }
    }
    let task=sqlx::query("SELECT revision, lifecycle::text AS lifecycle, to_jsonb(t) AS snapshot FROM olympus.task t WHERE id=$1 AND project_id=$2 FOR NO KEY UPDATE").bind(c.task_id.as_uuid()).bind(c.project_id.as_uuid()).fetch_optional(&mut *conn).await?.ok_or(StartRunError::TaskNotFound)?;
    let revision: i32 = task.try_get("revision")?;
    let lifecycle: TaskLifecycle = task
        .try_get::<String, _>("lifecycle")?
        .parse()
        .map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
    if check == LifecycleCheck::Start {
        check_start(conn, c.task_id, lifecycle).await?;
    }
    if revision != c.expected_task_revision {
        return Err(StartRunError::StaleTaskRevision { current: revision });
    }
    if check == LifecycleCheck::None {
        if lifecycle == TaskLifecycle::Cancelled {
            return Err(StartRunError::TaskCancelled);
        }
        refuse_live_run(conn, c.task_id).await?;
    }
    let wf=sqlx::query("SELECT id, revision, graph FROM olympus.workflow_revision WHERE project_id=$1 AND workflow_key=$2 ORDER BY revision DESC LIMIT 1").bind(c.project_id.as_uuid()).bind(&c.workflow_key).fetch_optional(&mut *conn).await?.ok_or(StartRunError::WorkflowNotFound)?;
    let wr: i32 = wf.try_get("revision")?;
    if c.expected_workflow_revision.is_some_and(|x| x != wr) {
        return Err(StartRunError::StaleWorkflowRevision { current: wr });
    }
    let wid: WorkflowRevisionId = WorkflowRevisionId::from_uuid(wf.try_get::<uuid::Uuid, _>("id")?);
    let graph: WorkflowGraph = serde_json::from_value(wf.try_get("graph")?)
        .map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
    let snapshot: serde_json::Value = task.try_get("snapshot")?;
    // An explicit task start without a limit gets the task's saved one. This follows the request
    // hash, so a repeat of the start stays the same request after the saved limit changes.
    if check == LifecycleCheck::Start && c.budget.max_cost_usd_micros.is_none() {
        c.budget.max_cost_usd_micros = snapshot["budget_usd_micros"].as_u64();
    }
    let now = clock.now();
    let id = RunId(new_id());
    sqlx::query("INSERT INTO olympus.run (id,project_id,task_id,task_revision,task_snapshot,workflow_revision_id,source_revision,role_policy,budget,route,semantics_version,status,created_by,created_at,updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,'running',$12,$13,$13)").bind(id.as_uuid()).bind(c.project_id.as_uuid()).bind(c.task_id.as_uuid()).bind(revision).bind(snapshot).bind(wid.as_uuid()).bind(&c.source_revision).bind(serde_json::to_value(&c.role_policy).expect("serializing a known JSON value succeeds")).bind(serde_json::to_value(&c.budget).expect("serializing a known JSON value succeeds")).bind(serde_json::to_value(&c.route).expect("serializing a known JSON value succeeds")).bind(version.0).bind(c.actor.as_history_string()).bind(now).execute(&mut *conn).await?;
    if fail == Some(InternalFailpoint::AfterRunInsert) {
        return Err(StartRunError::Injected);
    }
    let ready = graph.initial_ready_nodes();
    let mut steps = Vec::new();
    for node in &graph.nodes {
        let is_ready = ready.iter().any(|n| n.key == node.key);
        let step = StepView {
            id: StepId(new_id()),
            node_key: node.key.clone(),
            node_kind: node.kind,
            iteration: 0,
            status: if is_ready {
                StepStatus::Ready
            } else {
                StepStatus::Pending
            },
        };
        let kind =
            serde_json::to_value(node.kind).expect("serializing a known JSON value succeeds");
        let status = if is_ready { "ready" } else { "pending" };
        sqlx::query("INSERT INTO olympus.step (id,project_id,run_id,node_key,node_kind,iteration,status,max_attempts,available_at,created_at,updated_at) VALUES ($1,$2,$3,$4,$5::olympus.node_kind,0,$6::olympus.step_status,$7,$8,$8,$8)").bind(step.id.as_uuid()).bind(c.project_id.as_uuid()).bind(id.as_uuid()).bind(&node.key).bind(kind.as_str().expect("serializing a known JSON value succeeds")).bind(status).bind(c.budget.max_attempts_per_step as i32).bind(now).execute(&mut *conn).await?;
        steps.push(step);
    }
    if fail == Some(InternalFailpoint::AfterStepInsert) {
        return Err(StartRunError::Injected);
    }
    let payload = serde_json::json!({"schema_version":1,"workflow_revision":wr,"source_revision":c.source_revision,"semantics_version":version.0,"step_ids":steps.iter().map(|s|s.id).collect::<Vec<_>>()});
    for (event, step, payload) in std::iter::once(("workflow.run.created", None, payload)).chain(
        steps
            .iter()
            .filter(|s| s.status == StepStatus::Ready)
            .map(|s| {
                (
                    "workflow.step.ready",
                    Some(s.id),
                    serde_json::json!({"schema_version":1}),
                )
            }),
    ) {
        sqlx::query("INSERT INTO olympus.execution_history (id,project_id,run_id,step_id,event_name,schema_version,actor,payload,occurred_at) VALUES ($1,$2,$3,$4,$5,1,$6,$7,$8)").bind(new_id()).bind(c.project_id.as_uuid()).bind(id.as_uuid()).bind(step.map(|id| id.as_uuid())).bind(event).bind(c.actor.as_history_string()).bind(payload).bind(now).execute(&mut *conn).await?;
    }
    let out = StartRunOutput {
        run: RunView {
            id,
            project_id: c.project_id,
            task_id: c.task_id,
            task_revision: revision,
            workflow_key: c.workflow_key,
            workflow_revision: wr,
            workflow_revision_id: wid,
            source_revision: c.source_revision,
            semantics_version: version.0,
            status: RunStatus::Running,
            created_at: now,
        },
        steps,
        replayed: false,
    };
    sqlx::query("INSERT INTO olympus.request_key (project_id,scope,key,request_hash,status_code,response,created_at) VALUES ($1,'run.start',$2,$3,201,$4,$5)").bind(c.project_id.as_uuid()).bind(c.request_key.as_str()).bind(hash).bind(serde_json::to_value(&out).expect("serializing a known JSON value succeeds")).bind(now).execute(&mut *conn).await?;
    if fail == Some(InternalFailpoint::BeforeCommit) {
        return Err(StartRunError::Injected);
    }
    Ok(out)
}
