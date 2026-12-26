//! What the database and the fake GitHub hold of a run, without tokens or keys.

use serde_json::{Map, Value, json};
use sqlx::{PgPool, Row};

use olympus_domain::ids::RunId;

use super::{CI_WORKFLOW, Dirs, GITHUB_FILE, REPOSITORY, SliceError, setup};

const LIVE_PROVIDER: &str = "skipped: not authorized (fixture agents, checks and GitHub)";

/// One JSON object per row of `sql`, which takes the run and selects a `json` column.
async fn list(admin: &PgPool, run: RunId, sql: &'static str) -> Result<Vec<Value>, SliceError> {
    sqlx::query_scalar(sql)
        .bind(run.as_uuid())
        .fetch_all(admin)
        .await
        .map_err(setup("the report"))
}

async fn branches(admin: &PgPool, run: RunId) -> Result<Value, SliceError> {
    let rows = list(
        admin,
        run,
        "SELECT json_build_object('role', b.role, 'branch', b.branch, 'base_sha', b.base_sha, \
         'head_sha', (SELECT h.head_sha FROM olympus.role_branch_head h \
         WHERE h.role_branch_id = b.id ORDER BY h.seq DESC LIMIT 1)) \
         FROM olympus.role_branch b WHERE b.run_id = $1",
    )
    .await?;
    let mut branches = Map::new();
    for mut row in rows {
        let role = row.as_object_mut().and_then(|row| row.remove("role"));
        let role = role.as_ref().and_then(Value::as_str);
        let role = role.ok_or_else(|| SliceError::Setup("a branch without a role".into()))?;
        branches.insert(role.to_owned(), row);
    }
    Ok(Value::Object(branches))
}

/// Deploy operations, approvals and calls outside CI of the run, and what the fake GitHub was
/// asked beyond the fixture: a merge that the run did not record, another repository or another
/// workflow, and a `main` that is neither the source revision nor the recorded merge of the run.
async fn production_mutations(
    admin: &PgPool,
    dirs: &Dirs,
    run: RunId,
    source_revision: &str,
) -> Result<i64, SliceError> {
    let recorded: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM olympus.operation WHERE run_id = $1 AND kind = 'deploy') \
         + (SELECT count(*) FROM olympus.approval WHERE run_id = $1) \
         + (SELECT count(*) FROM olympus.tool_call WHERE run_id = $1 \
            AND request->>'environment' IS DISTINCT FROM 'ci')",
    )
    .bind(run.as_uuid())
    .fetch_one(admin)
    .await
    .map_err(setup("the report"))?;
    let merged: Option<String> =
        sqlx::query_scalar("SELECT merged_sha FROM olympus.candidate_merge WHERE run_id = $1")
            .bind(run.as_uuid())
            .fetch_optional(admin)
            .await
            .map_err(setup("the report"))?
            .flatten();
    let github =
        std::fs::read_to_string(dirs.work.join(GITHUB_FILE)).map_err(setup(GITHUB_FILE))?;
    let github: Value = serde_json::from_str(&github).map_err(setup(GITHUB_FILE))?;
    let count = |key: &str, mutates: fn(&Value) -> bool| {
        github[key]
            .as_array()
            .ok_or_else(|| SliceError::Setup(format!("{GITHUB_FILE} has no {key}")))
            .map(|entries| entries.iter().filter(|entry| mutates(entry)).count())
    };
    let merges = count("pull_requests", |pull| pull["merged"] != json!(false))?;
    let main = merged.as_deref().unwrap_or(source_revision);
    let asked = merges.saturating_sub(usize::from(merged.is_some()))
        + count("calls", |call| call["repository"] != json!(REPOSITORY))?
        + count("dispatches", |run| run["workflow"] != json!(CI_WORKFLOW))?
        + usize::from(github["main"].as_str() != Some(main));
    Ok(recorded + i64::try_from(asked).map_err(setup("the report"))?)
}

/// The caller fills `restart`.
pub async fn report(admin: &PgPool, dirs: &Dirs, run: RunId) -> Result<Value, SliceError> {
    let row = sqlx::query(
        "SELECT task_id, status::text AS status, source_revision FROM olympus.run WHERE id = $1",
    )
    .bind(run.as_uuid())
    .fetch_one(admin)
    .await
    .map_err(setup("the run"))?;
    let task: uuid::Uuid = row.get("task_id");
    let status: String = row.get("status");
    let source_revision: String = row.get("source_revision");
    let steps = list(
        admin,
        run,
        "SELECT json_build_object('node_key', node_key, 'iteration', iteration, \
         'status', status, 'step_id', id) \
         FROM olympus.step WHERE run_id = $1 ORDER BY created_at, node_key, iteration",
    )
    .await?;
    let attempts = list(
        admin,
        run,
        "SELECT json_build_object('attempt_id', j.attempt_id, 'node_key', s.node_key, \
         'iteration', s.iteration, 'outcome', j.outcome) \
         FROM olympus.agent_job j JOIN olympus.step s ON s.id = j.step_id \
         WHERE j.run_id = $1 ORDER BY j.created_at, j.attempt_id",
    )
    .await?;
    let verdicts = list(
        admin,
        run,
        "SELECT json_build_object('id', id, 'developer_sha', developer_sha, 'qa_sha', qa_sha, \
         'composed_tree_sha', composed_tree_sha, 'evidence_artifact_id', evidence_artifact_id) \
         FROM olympus.verification_verdict WHERE run_id = $1 ORDER BY seq DESC",
    )
    .await?;
    let artifacts = list(
        admin,
        run,
        "SELECT json_build_object('id', id, 'name', name) \
         FROM olympus.artifact WHERE run_id = $1 ORDER BY created_at, id",
    )
    .await?;
    let rework = list(
        admin,
        run,
        "SELECT json_build_object('gate', d.node_key, 'route', d.route, \
         'category', d.category, 'iteration', s.iteration) \
         FROM olympus.rework_decision d JOIN olympus.step s ON s.id = d.gate_step_id \
         WHERE d.run_id = $1 AND d.route <> 'pass' ORDER BY d.created_at",
    )
    .await?;
    let pull_requests = list(
        admin,
        run,
        "SELECT json_build_object('number', number, 'head_sha', head_sha) \
         FROM olympus.pull_request WHERE run_id = $1 ORDER BY number",
    )
    .await?;
    Ok(json!({
        "task_id": task.to_string(),
        "run_id": run.as_uuid().to_string(),
        "run_status": status,
        "steps": steps,
        "attempts": attempts,
        "branches": branches(admin, run).await?,
        "verdicts": verdicts,
        "artifacts": artifacts,
        "rework": rework,
        "pull_requests": pull_requests,
        "restart": {"orchestrator_restarts": 0, "api_restarts": 0},
        "live_provider": LIVE_PROVIDER,
        "production_mutations": production_mutations(admin, dirs, run, &source_revision).await?,
    }))
}
