use super::{
    graph::WorkflowGraph,
    run_input::{Budget, RolePolicy, Route},
    semantics::CURRENT,
};
use crate::{
    clock::Clock,
    domain::{
        actor::Actor,
        status::{NodeKind, RunStatus, StepStatus},
    },
    ids::{ProjectId, RunId, StepId, TaskId, WorkflowRevisionId, new_id},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Row};

#[derive(Debug, Clone)]
pub struct RequestKey(String);
impl TryFrom<String> for RequestKey {
    type Error = ();
    fn try_from(s: String) -> Result<Self, Self::Error> {
        if !s.is_empty()
            && s.len() <= 128
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._:-".contains(&c))
        {
            Ok(Self(s))
        } else {
            Err(())
        }
    }
}
impl TryFrom<&str> for RequestKey {
    type Error = ();
    fn try_from(s: &str) -> Result<Self, Self::Error> {
        Self::try_from(s.to_owned())
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FieldError {
    pub field: String,
    pub reason: String,
}
#[derive(Debug, Clone)]
pub struct StartRunCommand {
    pub project_id: ProjectId,
    pub request_key: RequestKey,
    pub task_id: TaskId,
    pub expected_task_revision: i32,
    pub workflow_key: String,
    pub expected_workflow_revision: Option<i32>,
    pub source_revision: String,
    pub role_policy: RolePolicy,
    pub budget: Budget,
    pub route: Route,
    pub actor: Actor,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartRunOutput {
    pub run: RunView,
    pub steps: Vec<StepView>,
    pub replayed: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunView {
    pub id: RunId,
    pub project_id: ProjectId,
    pub task_id: TaskId,
    pub task_revision: i32,
    pub workflow_key: String,
    pub workflow_revision: i32,
    pub workflow_revision_id: WorkflowRevisionId,
    pub source_revision: String,
    pub semantics_version: i32,
    pub status: RunStatus,
    pub created_at: DateTime<Utc>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepView {
    pub id: StepId,
    pub node_key: String,
    pub node_kind: NodeKind,
    pub iteration: i32,
    pub status: StepStatus,
}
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
    #[error("injected")]
    Injected,
    #[error("database: {0}")]
    Database(#[from] sqlx::Error),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InternalFailpoint {
    AfterRunInsert,
    AfterStepInsert,
    BeforeCommit,
}
pub async fn start_run(
    pool: &PgPool,
    clock: &dyn Clock,
    cmd: StartRunCommand,
) -> Result<StartRunOutput, StartRunError> {
    execute(pool, clock, cmd, None).await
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
        Some(match at {
            Failpoint::AfterRunInsert => InternalFailpoint::AfterRunInsert,
            Failpoint::AfterStepInsert => InternalFailpoint::AfterStepInsert,
            Failpoint::BeforeCommit => InternalFailpoint::BeforeCommit,
        }),
    )
    .await
}
async fn execute(
    pool: &PgPool,
    clock: &dyn Clock,
    c: StartRunCommand,
    fail: Option<InternalFailpoint>,
) -> Result<StartRunOutput, StartRunError> {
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
    let request = serde_json::json!({"project_id":c.project_id,"task_id":c.task_id,"expected_task_revision":c.expected_task_revision,"workflow_key":c.workflow_key,"expected_workflow_revision":c.expected_workflow_revision,"source_revision":c.source_revision,"role_policy":c.role_policy,"budget":c.budget,"route":c.route});
    let hash = Sha256::digest(
        serde_json::to_vec(&request).expect("serializing a known JSON value succeeds"),
    )
    .to_vec();
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(format!("{}:run.start:{}", c.project_id, c.request_key.0))
        .execute(&mut *tx)
        .await?;
    if let Some(row)=sqlx::query("SELECT request_hash,response FROM olympus.request_key WHERE project_id=$1 AND scope='run.start' AND key=$2").bind(c.project_id.as_uuid()).bind(&c.request_key.0).fetch_optional(&mut *tx).await? { let old:Vec<u8>=row.try_get("request_hash")?; if old!=hash{return Err(StartRunError::KeyConflict)} let v:serde_json::Value=row.try_get("response")?; let mut out:StartRunOutput=serde_json::from_value(v).map_err(|e|sqlx::Error::Decode(Box::new(e)))?; out.replayed=true; return Ok(out) }
    let task=sqlx::query("SELECT revision, to_jsonb(t) AS snapshot FROM olympus.task t WHERE id=$1 AND project_id=$2 FOR SHARE").bind(c.task_id.as_uuid()).bind(c.project_id.as_uuid()).fetch_optional(&mut *tx).await?.ok_or(StartRunError::TaskNotFound)?;
    let revision: i32 = task.try_get("revision")?;
    if revision != c.expected_task_revision {
        return Err(StartRunError::StaleTaskRevision { current: revision });
    }
    let wf=sqlx::query("SELECT id, revision, graph FROM olympus.workflow_revision WHERE project_id=$1 AND workflow_key=$2 ORDER BY revision DESC LIMIT 1").bind(c.project_id.as_uuid()).bind(&c.workflow_key).fetch_optional(&mut *tx).await?.ok_or(StartRunError::WorkflowNotFound)?;
    let wr: i32 = wf.try_get("revision")?;
    if c.expected_workflow_revision.is_some_and(|x| x != wr) {
        return Err(StartRunError::StaleWorkflowRevision { current: wr });
    }
    let wid: WorkflowRevisionId = WorkflowRevisionId::from_uuid(wf.try_get::<uuid::Uuid, _>("id")?);
    let graph: WorkflowGraph = serde_json::from_value(wf.try_get("graph")?)
        .map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
    let now = clock.now();
    let id = RunId(new_id());
    sqlx::query("INSERT INTO olympus.run (id,project_id,task_id,task_revision,task_snapshot,workflow_revision_id,source_revision,role_policy,budget,route,semantics_version,status,created_by,created_at,updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,'running',$12,$13,$13)").bind(id.as_uuid()).bind(c.project_id.as_uuid()).bind(c.task_id.as_uuid()).bind(revision).bind(task.try_get::<serde_json::Value,_>("snapshot")?).bind(wid.as_uuid()).bind(&c.source_revision).bind(serde_json::to_value(&c.role_policy).expect("serializing a known JSON value succeeds")).bind(serde_json::to_value(&c.budget).expect("serializing a known JSON value succeeds")).bind(serde_json::to_value(&c.route).expect("serializing a known JSON value succeeds")).bind(CURRENT.0).bind(c.actor.as_history_string()).bind(now).execute(&mut *tx).await?;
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
        sqlx::query("INSERT INTO olympus.step (id,project_id,run_id,node_key,node_kind,iteration,status,max_attempts,available_at,created_at,updated_at) VALUES ($1,$2,$3,$4,$5::olympus.node_kind,0,$6::olympus.step_status,$7,$8,$8,$8)").bind(step.id.as_uuid()).bind(c.project_id.as_uuid()).bind(id.as_uuid()).bind(&node.key).bind(kind.as_str().expect("serializing a known JSON value succeeds")).bind(status).bind(c.budget.max_attempts_per_step as i32).bind(now).execute(&mut *tx).await?;
        steps.push(step);
    }
    if fail == Some(InternalFailpoint::AfterStepInsert) {
        return Err(StartRunError::Injected);
    }
    let payload = serde_json::json!({"schema_version":1,"workflow_revision":wr,"source_revision":c.source_revision,"semantics_version":CURRENT.0,"step_ids":steps.iter().map(|s|s.id).collect::<Vec<_>>()});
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
        sqlx::query("INSERT INTO olympus.execution_history (id,project_id,run_id,step_id,event_name,schema_version,actor,payload,occurred_at) VALUES ($1,$2,$3,$4,$5,1,$6,$7,$8)").bind(new_id()).bind(c.project_id.as_uuid()).bind(id.as_uuid()).bind(step.map(|id| id.as_uuid())).bind(event).bind(c.actor.as_history_string()).bind(payload).bind(now).execute(&mut *tx).await?;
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
            semantics_version: CURRENT.0,
            status: RunStatus::Running,
            created_at: now,
        },
        steps,
        replayed: false,
    };
    sqlx::query("INSERT INTO olympus.request_key (project_id,scope,key,request_hash,status_code,response,created_at) VALUES ($1,'run.start',$2,$3,201,$4,$5)").bind(c.project_id.as_uuid()).bind(&c.request_key.0).bind(hash).bind(serde_json::to_value(&out).expect("serializing a known JSON value succeeds")).bind(now).execute(&mut *tx).await?;
    if fail == Some(InternalFailpoint::BeforeCommit) {
        return Err(StartRunError::Injected);
    }
    tx.commit().await?;
    Ok(out)
}
