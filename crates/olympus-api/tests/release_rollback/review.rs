//! The review clarifications of 2026-12-26 and the guarantees the review found untested.

use axum::http::StatusCode;
use olympus_app::release::approval::{ClaimRequest, GuardError, ReleaseApproval};
use olympus_domain::{ids::RunId, release::approval::ClaimDenial};
use olympus_postgres::release::PgReleaseApproval;
use olympus_testkit::release::{claim_request, deploy_caller, release_digest, release_source_sha};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::scene::{
    Previous, Scene, TARGET, current, previous, previous_sha, proposed, scene, statement,
};

fn subject(statement: Uuid) -> Value {
    json!({"target":TARGET,"image_digest":previous(),"source_sha":previous_sha(),
        "verification_revision":statement.to_string()})
}

/// The owner's decision on the `approval` node of the rollback run.
async fn decide(scene: &Scene, run: RunId, decision: &str, statement: Uuid) -> (StatusCode, Value) {
    let owner = scene.session("owner").await;
    let uri = format!(
        "/api/v1/projects/{}/runs/{run}/steps/approval/decision",
        scene.project
    );
    let body = json!({"decision":decision,"subject":subject(statement),"comment":""});
    scene.post(&owner, &uri, &body).await
}

fn view_uri(scene: &Scene, run: RunId) -> String {
    format!(
        "/api/v1/projects/{}/runs/{run}/approval/approval",
        scene.project
    )
}

#[tokio::test]
async fn later_observation_stops_preparation_of_an_older_finding() {
    let scene = scene(Previous::Unobserved).await;
    scene.close_finding().await;
    scene.record(&statement()).await;
    scene.deploy("REL-2", &release_digest('3')).await;
    scene.set_live_digest(&current()).await;

    assert_eq!(scene.prepare().await, 0);
    assert_eq!(scene.count("release_rollback").await, 0);
    assert_eq!(scene.rollback(scene.run).await, Value::Null);
}

#[tokio::test]
async fn later_observation_makes_a_waiting_rollback_stale() {
    let (scene, run, statement) = proposed().await;
    scene.deploy("REL-2", &release_digest('3')).await;
    scene.set_live_digest(&current()).await;

    let (status, body) = decide(&scene, run, "approved", statement).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "candidate_stale_target", "{body}");
    for table in ["signal", "release_approval", "operation"] {
        assert_eq!(scene.count_of(table, run).await, 0, "{table}");
    }
    let (status, body) = scene.get(&view_uri(&scene, run)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["approval"]["state"], "superseded", "{body}");
}

#[tokio::test]
async fn different_rollback_graph_is_not_used() {
    let scene = scene(Previous::Unobserved).await;
    scene.close_finding().await;
    scene.record(&statement()).await;
    // Somebody published the default graph under the `rollback` key.
    scene
        .world
        .exec(&format!(
            "INSERT INTO olympus.workflow_revision (id, project_id, workflow_key, revision, schema_version, graph, graph_sha256, published_by, published_at) \
             SELECT gen_random_uuid(), project_id, 'rollback', 1, schema_version, graph, graph_sha256, published_by, published_at \
             FROM olympus.workflow_revision WHERE project_id = '{}' AND workflow_key = 'default'",
            scene.project
        ))
        .await;
    assert_eq!(scene.prepare().await, 1);

    let rows = scene
        .world
        .json(
            "SELECT jsonb_build_object('revision', w.revision, 'graph', w.graph) \
             FROM olympus.release_rollback x JOIN olympus.run r ON r.id = x.run_id \
             JOIN olympus.workflow_revision w ON w.id = r.workflow_revision_id",
        )
        .await;
    let [row] = rows.as_slice() else {
        panic!("one rollback run: {rows:?}");
    };
    assert_eq!(row["revision"], 2, "{row}");
    let nodes = row["graph"]["nodes"].as_array().expect("nodes");
    let keys: Vec<(&Value, &Value)> = nodes.iter().map(|n| (&n["key"], &n["kind"])).collect();
    assert_eq!(
        keys,
        [
            (&json!("approval"), &json!("human")),
            (&json!("deploy"), &json!("operation"))
        ],
        "{row}"
    );
    assert_eq!(nodes[0]["config"], json!({"approval_scope":"rollback"}));
    assert_eq!(nodes[1]["config"], json!({"operation":"deploy"}));
    let edges = row["graph"]["edges"].as_array().expect("edges");
    assert_eq!(edges.len(), 1, "{row}");
}

#[tokio::test]
async fn statement_contradicting_a_stored_candidate_is_rejected() {
    // The candidate of the previous digest was built from `release_source_sha`.
    let scene = scene(Previous::ObservedHealthy).await;
    let owner = scene.session("owner").await;
    let uri = scene.statement_uri(TARGET);

    let (status, body) = scene.post(&owner, &uri, &statement()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "statement_conflict", "{body}");
    assert_eq!(scene.count("release_rollback_statement").await, 0);

    let mut matching = statement();
    matching["to_source_sha"] = json!(release_source_sha());
    scene.record(&matching).await;
}

/// Copies an approval row with another action and returns the violated constraint. A CHECK is
/// tested before the primary key, so the copy never reaches it.
async fn relabel(scene: &Scene, run: RunId, action: &str) -> Option<String> {
    let sql = format!(
        "INSERT INTO olympus.release_approval SELECT (jsonb_populate_record(NULL::olympus.release_approval, \
         to_jsonb(ra) || jsonb_build_object('action', '{action}'))).* \
         FROM olympus.release_approval ra WHERE run_id = '{run}'"
    );
    let refused = sqlx::query(&sql)
        .execute(&scene.world.db.admin)
        .await
        .expect_err("a relabelled approval is refused");
    refused
        .as_database_error()
        .and_then(|error| error.constraint())
        .map(str::to_owned)
}

#[tokio::test]
async fn approval_binding_is_checked_by_the_database() {
    let (scene, run, statement) = proposed().await;
    let (status, body) = decide(&scene, run, "approved", statement).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let expected = Some("release_approval_binding".to_owned());
    // A deploy without a candidate, and a rollback with one.
    assert_eq!(relabel(&scene, run, "deploy").await, expected);
    assert_eq!(relabel(&scene, scene.run, "rollback").await, expected);
}

#[tokio::test]
async fn rejected_rollback_is_not_proposed_again() {
    let (scene, run, statement) = proposed().await;
    let (status, body) = decide(&scene, run, "rejected", statement).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (runs, tasks) = (scene.count("run").await, scene.count("task").await);

    assert_eq!(scene.prepare().await, 0);
    assert_eq!(scene.count("run").await, runs);
    assert_eq!(scene.count("task").await, tasks);
    assert_eq!(scene.count("release_rollback").await, 1);
    assert_eq!(scene.count_of("release_approval", run).await, 0);
    assert_eq!(scene.count_of("operation", run).await, 0);
    let view = scene.rollback(scene.run).await;
    assert_eq!(view["rollback_run_id"], json!(run), "{view}");
}

#[tokio::test]
async fn approved_rollback_can_be_revoked() {
    let (scene, run, statement) = proposed().await;
    let owner = scene.session("owner").await;
    let revoke = format!("{}/revoke", view_uri(&scene, run));
    let reason = json!({"reason":"not now"});
    let (status, body) = scene.post(&owner, &revoke, &reason).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"]["code"], "approval_not_found", "{body}");

    let (status, body) = decide(&scene, run, "approved", statement).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    for expected in ["revoked", "duplicate"] {
        let (status, body) = scene.post(&owner, &revoke, &reason).await;
        assert_eq!((status, body), (StatusCode::OK, json!({"status":expected})));
    }
    let (_, body) = scene.get(&view_uri(&scene, run)).await;
    assert_eq!(body["approval"]["state"], "revoked", "{body}");

    let approval: Uuid =
        sqlx::query_scalar("SELECT approval_id FROM olympus.release_approval WHERE run_id = $1")
            .bind(run.as_uuid())
            .fetch_one(&scene.world.db.admin)
            .await
            .expect("the approval");
    let port = PgReleaseApproval::new(scene.world.db.app.clone(), scene.world.clock.clone());
    let request = ClaimRequest {
        live_digest: Some(current()),
        ..claim_request(approval, &subject(statement), "900")
    };
    let refused = port.claim(&deploy_caller(scene.project), request).await;
    assert!(
        matches!(refused, Err(GuardError::Denied(ClaimDenial::Revoked))),
        "{refused:?}"
    );
}
