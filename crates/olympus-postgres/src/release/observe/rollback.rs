//! Prepares the one rollback run of a finding. It approves, reserves and dispatches nothing.

use olympus_app::{reads::ReadError, runs::StartRunCommand};
use olympus_domain::{
    domain::status::NodeKind,
    ids::{ProjectId, RunId},
    release::rollback::evaluate,
    tasks::Brief,
    workflow::{
        graph::{EdgeKind, GraphEdge, GraphNode, WorkflowGraph},
        request_key::RequestKey,
        run_input::{Budget, RolePolicy, Route, RouteKind},
        semantics::SemanticsPolicy,
    },
};
use serde_json::{Value, json};
use sqlx::PgConnection;

use super::{PgReleaseObservations, observer, read_error};
use crate::{
    release::{
        lock_target,
        rollback::{Observed, observed, unproposed},
    },
    storage::history::{self, NewHistory},
    tasks::{Draft, audit_draft, insert_draft, lock_task_keys},
    workflow::{
        revisions::{insert_revision, lock_publish},
        start_run::{LifecycleCheck, insert_run},
    },
};

const WORKFLOW: &str = "rollback";
const CRITERION: &str = "Previous digest restored";
const MAX_WALL_CLOCK_MS: u64 = 604_800_000;

/// The owner's approval, then the deploy.
fn graph() -> WorkflowGraph {
    let node = |key: &str, kind, config: Value| GraphNode {
        key: key.to_owned(),
        kind,
        title: key.to_owned(),
        role: None,
        config,
    };
    WorkflowGraph {
        schema_version: 1,
        nodes: vec![
            node(
                "approval",
                NodeKind::Human,
                json!({"approval_scope":"rollback"}),
            ),
            node("deploy", NodeKind::Operation, json!({"operation":"deploy"})),
        ],
        edges: vec![GraphEdge {
            from: "approval".to_owned(),
            to: "deploy".to_owned(),
            kind: EdgeKind::Next,
            max_iterations: None,
        }],
    }
}

/// Publishes the graph as the next revision unless the latest one already is it.
async fn publish_required(
    conn: &mut PgConnection,
    at: chrono::DateTime<chrono::Utc>,
    project: ProjectId,
) -> Result<(), sqlx::Error> {
    lock_publish(conn, project, WORKFLOW).await?;
    let current: Option<bool> = sqlx::query_scalar("SELECT graph = $3 FROM olympus.workflow_revision WHERE project_id = $1 AND workflow_key = $2 ORDER BY revision DESC LIMIT 1")
        .bind(project.as_uuid())
        .bind(WORKFLOW)
        .bind(sqlx::types::Json(graph()))
        .fetch_optional(&mut *conn)
        .await?;
    if current != Some(true) {
        insert_revision(conn, at, project, WORKFLOW, &graph(), &observer()).await?;
    }
    Ok(())
}

impl PgReleaseObservations {
    pub(super) async fn prepare_due(&self) -> Result<u32, ReadError> {
        let mut conn = self.pool.acquire().await.map_err(read_error)?;
        let found = unproposed(&mut conn).await.map_err(read_error)?;
        drop(conn);
        let mut created = 0;
        for candidate in found {
            if evaluate(&candidate.facts).is_err() {
                continue;
            }
            // A failing one does not hold back the others.
            match self.prepare(&candidate).await {
                Ok(true) => created += 1,
                Ok(false) => {}
                Err(error) => {
                    let id = candidate.observation;
                    tracing::error!(%error, %id, "cannot prepare a rollback");
                }
            }
        }
        Ok(created)
    }

    /// Whether the run was created; `false` when the facts changed before the locks were held.
    async fn prepare(&self, candidate: &Observed) -> Result<bool, ReadError> {
        let project = candidate.project;
        let mut tx = self.pool.begin().await.map_err(read_error)?;
        lock_task_keys(&mut tx, project).await.map_err(read_error)?;
        lock_target(&mut tx, project, &candidate.target_name)
            .await
            .map_err(read_error)?;
        let current = observed(&mut tx, candidate.observation)
            .await
            .map_err(read_error)?;
        let Some((statement, source_sha)) = current
            .statement
            .clone()
            .filter(|_| current.live && current.rollback_run.is_none())
            .filter(|_| evaluate(&current.facts).is_ok())
        else {
            return Ok(false);
        };
        let now = self.clock.now();
        let actor = observer();
        publish_required(&mut tx, now, project)
            .await
            .map_err(read_error)?;
        let title = format!(
            "Rollback: {} generation {}",
            current.target_name, current.generation
        );
        let brief = Brief {
            expected_result: format!(
                "Restore the digest before the regression of observation {}.",
                current.observation
            ),
            acceptance_criteria: vec![CRITERION.to_owned()],
            ..Brief::default()
        };
        let draft = Draft {
            title: &title,
            brief,
            actor: &actor,
            at: now,
        };
        let task = insert_draft(&mut tx, project, draft)
            .await
            .map_err(read_error)?;
        let command = StartRunCommand {
            project_id: project,
            task_id: task.id,
            request_key: RequestKey::try_from(format!("rollback:{}", current.observation))
                .map_err(read_error)?,
            expected_task_revision: task.revision,
            workflow_key: WORKFLOW.to_owned(),
            expected_workflow_revision: None,
            source_revision: source_sha,
            role_policy: RolePolicy {
                schema_version: 1,
                roles: Default::default(),
            },
            budget: Budget {
                schema_version: 1,
                max_wall_clock_ms: MAX_WALL_CLOCK_MS,
                max_attempts_per_step: 3,
                max_cost_usd_micros: None,
            },
            route: Route {
                schema_version: 1,
                kind: RouteKind::ProductionOnly,
                targets: vec!["production".to_owned()],
            },
            actor: actor.clone(),
        };
        let version = SemanticsPolicy::release().current;
        let run: RunId = insert_run(
            &mut tx,
            self.clock.as_ref(),
            command,
            version,
            LifecycleCheck::None,
            None,
            None,
        )
        .await
        .map_err(read_error)?
        .run
        .id;
        sqlx::query("INSERT INTO olympus.release_rollback (observation_id, project_id, target_id, statement_id, run_id, created_at) VALUES ($1,$2,$3,$4,$5,$6)")
            .bind(current.observation)
            .bind(project.as_uuid())
            .bind(current.target)
            .bind(statement)
            .bind(run.as_uuid())
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(read_error)?;
        let event = NewHistory {
            project_id: project,
            run_id: run,
            step_id: None,
            attempt_id: None,
            event_name: "release.rollback.proposed",
            from_status: None,
            to_status: None,
            cause: None,
            actor: actor.clone(),
            payload: json!({"schema_version":1,"observation_id":current.observation}),
            occurred_at: now,
        };
        history::append(&mut tx, &event).await.map_err(read_error)?;
        audit_draft(&mut tx, project, task.id, &actor, now)
            .await
            .map_err(read_error)?;
        tx.commit().await.map_err(read_error)?;
        Ok(true)
    }
}
