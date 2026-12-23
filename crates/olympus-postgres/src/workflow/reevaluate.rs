//! What a resumed run owes to steps that settled while it was parked or held. A settlement on a
//! run that is not running records the step only, so the run is evaluated again when it resumes.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use olympus_domain::{
    domain::actor::Actor,
    ids::{ProjectId, RunId, StepId},
    workflow::{
        graph::{EdgeKind, GraphEdge, WorkflowGraph},
        settlement,
    },
};
use sqlx::{PgConnection, Row};

use crate::{
    ids::new_id,
    storage::{
        StorageError,
        history::{self, NewHistory},
    },
};

/// A running run and who is moving it on.
pub(crate) struct RunContext<'a> {
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub actor: &'a Actor,
    pub now: DateTime<Utc>,
}

impl RunContext<'_> {
    fn event(
        &self,
        step_id: Option<StepId>,
        event_name: &'static str,
        from: &str,
        to: &str,
    ) -> NewHistory {
        NewHistory {
            project_id: self.project_id,
            run_id: self.run_id,
            step_id,
            attempt_id: None,
            event_name,
            from_status: Some(from.into()),
            to_status: Some(to.into()),
            cause: None,
            actor: self.actor.clone(),
            payload: serde_json::json!({"schema_version":1}),
            occurred_at: self.now,
        }
    }
}

/// The newest iteration of each node, and the gates whose newest iteration failed its check.
struct Latest {
    steps: HashMap<String, (StepId, String)>,
    failed_gates: Vec<String>,
}

async fn latest(conn: &mut PgConnection, run_id: RunId) -> Result<Latest, StorageError> {
    let rows = sqlx::query("SELECT DISTINCT ON (node_key) id,node_key,status::text AS status,EXISTS(SELECT 1 FROM olympus.step_receipt r WHERE r.step_id=s.id AND r.outcome='gate_failed') AS gate_failed FROM olympus.step s WHERE run_id=$1 ORDER BY node_key,iteration DESC")
        .bind(run_id.as_uuid())
        .fetch_all(&mut *conn)
        .await?;
    let mut steps = HashMap::new();
    let mut failed_gates = Vec::new();
    for row in rows {
        let node: String = row.try_get("node_key")?;
        if row.try_get("gate_failed")? {
            failed_gates.push(node.clone());
        }
        let step = StepId::from_uuid(row.try_get("id")?);
        steps.insert(node, (step, row.try_get("status")?));
    }
    Ok(Latest {
        steps,
        failed_gates,
    })
}

fn rework_edge<'a>(graph: &'a WorkflowGraph, gate: &str) -> Option<&'a GraphEdge> {
    graph
        .edges
        .iter()
        .find(|edge| edge.kind == EdgeKind::Rework && edge.from == gate)
}

async fn newest_iteration(
    conn: &mut PgConnection,
    run_id: RunId,
    node_key: &str,
) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar("SELECT max(iteration) FROM olympus.step WHERE run_id=$1 AND node_key=$2")
        .bind(run_id.as_uuid())
        .bind(node_key)
        .fetch_one(conn)
        .await
}

/// Adds the next iteration of the steps between the rework target and the gate, with the
/// target ready. While an iteration of the target is unfinished, the gate joins it instead: only
/// the steps that already ran are added again, so two gates never open the same target twice.
/// Returns the new steps; the first list is all of them, the second the ready.
pub(crate) async fn start_rework(
    conn: &mut PgConnection,
    run: &RunContext<'_>,
    graph: &WorkflowGraph,
    gate_step: StepId,
    edge: &GraphEdge,
) -> Result<(Vec<StepId>, Vec<StepId>), StorageError> {
    let nodes = settlement::rework_nodes(graph, &edge.from, &edge.to);
    let rows: Vec<(String, i32, String)> = sqlx::query_as("SELECT DISTINCT ON (node_key) node_key,iteration,status::text FROM olympus.step WHERE run_id=$1 AND node_key = ANY($2) ORDER BY node_key,iteration DESC")
        .bind(run.run_id.as_uuid())
        .bind(&nodes)
        .fetch_all(&mut *conn)
        .await?;
    let open = rows
        .iter()
        .find(|(node, _, status)| {
            *node == edge.to
                && matches!(status.as_str(), "pending" | "ready" | "claimed" | "blocked")
        })
        .map(|(_, iteration, _)| *iteration);
    let missing: Vec<&(String, i32, String)> = rows
        .iter()
        .filter(|(node, _, status)| open.is_none() || (*node != edge.to && status != "pending"))
        .collect();
    // Above every node that is added: a rerun may have taken one of them past the target.
    let above = missing.iter().map(|(_, newest, _)| newest + 1).max();
    let iteration = above.max(open).unwrap_or(0);
    let mut created = Vec::new();
    let mut ready = Vec::new();
    for (node_key, _, _) in missing {
        let id = StepId::from_uuid(new_id());
        let target = *node_key == edge.to;
        sqlx::query("INSERT INTO olympus.step (id,project_id,run_id,node_key,node_kind,iteration,status,max_attempts,available_at,created_at,updated_at) SELECT $1,s.project_id,s.run_id,s.node_key,s.node_kind,$2,$3::olympus.step_status,(r.budget->>'max_attempts_per_step')::int,$4,$4,$4 FROM olympus.step s JOIN olympus.run r ON r.id=s.run_id WHERE s.run_id=$5 AND s.node_key=$6 ORDER BY s.iteration DESC LIMIT 1")
            .bind(id.as_uuid())
            .bind(iteration)
            .bind(if target { "ready" } else { "pending" })
            .bind(run.now)
            .bind(run.run_id.as_uuid())
            .bind(node_key)
            .execute(&mut *conn)
            .await?;
        created.push(id);
        if target {
            ready.push(id);
        }
    }
    let event = NewHistory {
        payload: serde_json::json!({"schema_version":1,"gate":edge.from,"target":edge.to,"iteration":iteration}),
        ..run.event(
            Some(gate_step),
            "workflow.rework.started",
            "rejected",
            "rejected",
        )
    };
    history::append(conn, &event).await?;
    Ok((created, ready))
}

/// Does what the settlements made while the run was not running would have done: fails or
/// blocks the run, starts rework, or makes the unblocked steps ready and finishes a run whose
/// steps all succeeded. The run must be `running` and locked.
pub(crate) async fn settle(
    conn: &mut PgConnection,
    run: &RunContext<'_>,
) -> Result<(), StorageError> {
    let graph: serde_json::Value = sqlx::query_scalar("SELECT w.graph FROM olympus.run r JOIN olympus.workflow_revision w ON w.id=r.workflow_revision_id WHERE r.id=$1")
        .bind(run.run_id.as_uuid())
        .fetch_one(&mut *conn)
        .await?;
    let graph: WorkflowGraph =
        serde_json::from_value(graph).map_err(|error| sqlx::Error::Decode(Box::new(error)))?;
    let mut state = latest(conn, run.run_id).await?;
    let in_status = |status: &str| {
        let mut found: Vec<(&String, StepId)> = state
            .steps
            .iter()
            .filter(|(_, (_, found))| found == status)
            .map(|(node, (id, _))| (node, *id))
            .collect();
        found.sort_by(|a, b| a.0.cmp(b.0));
        found
    };
    if let Some(&(_, step)) = in_status("failed").first() {
        return stop_run(conn, run, step, "failed", "step_failed").await;
    }
    // Parked steps are `blocked` too; only a gate at its rework limit blocks the run.
    if let Some(&(_, step)) = in_status("blocked")
        .iter()
        .find(|(node, _)| state.failed_gates.contains(node))
    {
        return stop_run(conn, run, step, "blocked", "rework_limit_reached").await;
    }
    let mut reworks = Vec::new();
    for (node, step) in in_status("rejected") {
        match rework_edge(&graph, node).filter(|_| state.failed_gates.contains(node)) {
            Some(edge) => reworks.push((step, edge)),
            None => return stop_run(conn, run, step, "blocked", "step_rejected").await,
        }
    }
    if !reworks.is_empty() {
        for (step, edge) in reworks {
            // An earlier gate of this pass may have used up the iterations of a shared target.
            if newest_iteration(conn, run.run_id, &edge.to).await?
                >= edge.max_iterations.unwrap_or(0) as i32
            {
                sqlx::query("UPDATE olympus.step SET status='blocked',updated_at=$2 WHERE id=$1")
                    .bind(step.as_uuid())
                    .bind(run.now)
                    .execute(&mut *conn)
                    .await?;
                let event = run.event(Some(step), "workflow.step.blocked", "rejected", "blocked");
                history::append(conn, &event).await?;
                return stop_run(conn, run, step, "blocked", "rework_limit_reached").await;
            }
            start_rework(conn, run, &graph, step, edge).await?;
        }
        state = latest(conn, run.run_id).await?;
    }
    let latest = state.steps;
    let mut ready: Vec<StepId> = latest
        .iter()
        .filter(|(_, (_, status))| status == "succeeded")
        .flat_map(|(node, _)| settlement::ready_nodes(&graph, node, &latest))
        .collect();
    ready.sort_by_key(|id| id.as_uuid());
    ready.dedup();
    for step in ready {
        sqlx::query("UPDATE olympus.step SET status='ready',available_at=$2,updated_at=$2 WHERE id=$1 AND status='pending'")
            .bind(step.as_uuid())
            .bind(run.now)
            .execute(&mut *conn)
            .await?;
        let event = run.event(Some(step), "workflow.step.ready", "pending", "ready");
        history::append(conn, &event).await?;
    }
    if settlement::all_succeeded(&latest) {
        sqlx::query(
            "UPDATE olympus.run SET status='succeeded',updated_at=$2,finished_at=$2 WHERE id=$1",
        )
        .bind(run.run_id.as_uuid())
        .bind(run.now)
        .execute(&mut *conn)
        .await?;
        let event = run.event(None, "workflow.run.succeeded", "running", "succeeded");
        history::append(conn, &event).await?;
    }
    Ok(())
}

async fn stop_run(
    conn: &mut PgConnection,
    run: &RunContext<'_>,
    step: StepId,
    status: &str,
    reason: &str,
) -> Result<(), StorageError> {
    sqlx::query("UPDATE olympus.run SET status=$2::olympus.run_status,status_reason=$3,updated_at=$4,finished_at=CASE WHEN $2='failed' THEN $4 ELSE finished_at END WHERE id=$1")
        .bind(run.run_id.as_uuid())
        .bind(status)
        .bind(reason)
        .bind(run.now)
        .execute(&mut *conn)
        .await?;
    sqlx::query("INSERT INTO olympus.finding (id,project_id,run_id,step_id,kind,severity,summary,created_at) VALUES ($1,$2,$3,$4,$5,'blocking',$5,$6)")
        .bind(new_id())
        .bind(run.project_id.as_uuid())
        .bind(run.run_id.as_uuid())
        .bind(step.as_uuid())
        .bind(reason)
        .bind(run.now)
        .execute(&mut *conn)
        .await?;
    let event_name = if status == "failed" {
        "workflow.run.failed"
    } else {
        "workflow.run.blocked"
    };
    let event = run.event(Some(step), event_name, "running", status);
    history::append(conn, &event).await?;
    Ok(())
}
