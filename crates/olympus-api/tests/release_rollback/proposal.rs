//! What is proposed, what blocks it, and where the proposal is delivered.

use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::scene::{
    Previous, Scene, TARGET, current, previous, previous_sha, proposed, scene, statement,
};

#[tokio::test]
async fn finding_prepares_one_rollback_run_to_the_previous_digest() {
    let scene = scene(Previous::Unobserved).await;
    scene.close_finding().await;
    scene.record(&statement()).await;
    let operations = scene.count("operation").await;
    let approvals = scene.count("release_approval").await;
    assert_eq!(scene.prepare().await, 1);

    let runs = scene.rollback_runs().await;
    let [run] = runs.as_slice() else {
        panic!("one rollback run: {runs:?}");
    };
    let run = olympus_domain::ids::RunId(*run);
    assert_ne!(run, scene.run);
    let rows = scene
        .world
        .json(&format!(
            "SELECT jsonb_build_object('title', t.title, 'lifecycle', t.lifecycle, 'brief', t.brief, \
             'source', r.source_revision, 'workflow', w.workflow_key, 'revision', w.revision, \
             'incident', EXISTS(SELECT 1 FROM olympus.release_incident i WHERE i.task_id = t.id)) \
             FROM olympus.run r JOIN olympus.task t ON t.id = r.task_id \
             JOIN olympus.workflow_revision w ON w.id = r.workflow_revision_id WHERE r.id = '{run}'"
        ))
        .await;
    let [row] = rows.as_slice() else {
        panic!("one run: {rows:?}");
    };
    assert_eq!(row["title"], format!("Rollback: {TARGET} generation 7"));
    assert_eq!(row["lifecycle"], "draft", "{row}");
    assert_eq!(
        row["brief"]["acceptance_criteria"],
        json!(["Previous digest restored"])
    );
    assert_eq!(row["source"], previous_sha());
    assert_eq!(row["workflow"], "rollback");
    assert_eq!(row["revision"], 1);
    assert_eq!(row["incident"], false, "the incident task is not used");
    let history = scene
        .world
        .count(&format!(
            "SELECT count(*) FROM olympus.execution_history WHERE run_id = '{run}' AND event_name = 'release.rollback.proposed'"
        ))
        .await;
    assert_eq!(history, 1);

    // Preparing is not executing.
    assert_eq!(scene.count("operation").await, operations);
    assert_eq!(scene.count("release_approval").await, approvals);

    olympus_testkit::release::advance_to_approval(&scene.world.db, &scene.world.clock, run).await;
    let waiting = scene
        .world
        .count(&format!(
            "SELECT count(*) FROM olympus.step WHERE run_id = '{run}' AND node_key = 'approval' AND status = 'waiting'"
        ))
        .await;
    assert_eq!(waiting, 1);

    let expected = json!({"state":"proposed","blocked_reason":null,"rollback_run_id":run,
        "approval_page":format!("/#approval/{}/{run}/approval", scene.project)});
    let view = scene.rollback(scene.run).await;
    for key in [
        "state",
        "blocked_reason",
        "rollback_run_id",
        "approval_page",
    ] {
        assert_eq!(view[key], expected[key], "{key} of {view}");
    }
    assert!(view["observation_id"].is_string(), "{view}");
    let observer = scene.session("observer").await;
    let uri = format!(
        "/api/v1/projects/{}/runs/{}/rollback",
        scene.project, scene.run
    );
    let (status, body) = scene.world.portal(&observer, "GET", &uri, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["rollback"], view);
    let absent = format!(
        "/api/v1/projects/{}/runs/{}/rollback",
        scene.project,
        olympus_testkit::new_id()
    );
    let (status, body) = scene.get(&absent).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"]["code"], "run_not_found", "{body}");

    let (runs, tasks) = (scene.count("run").await, scene.count("task").await);
    assert_eq!(scene.prepare().await, 0);
    assert_eq!(scene.count("run").await, runs);
    assert_eq!(scene.count("task").await, tasks);
    assert_eq!(scene.count("release_rollback").await, 1);
}

/// Nothing is prepared and the read route names the reason.
async fn assert_blocked(scene: &Scene, reason: &str) {
    let runs = scene.count("run").await;
    assert_eq!(scene.prepare().await, 0, "{reason}");
    assert_eq!(scene.count("run").await, runs);
    assert_eq!(scene.count("release_rollback").await, 0);
    let view = scene.rollback(scene.run).await;
    assert_eq!(view["state"], "blocked", "{view}");
    assert_eq!(view["blocked_reason"], reason, "{view}");
    assert_eq!(view["rollback_run_id"], Value::Null, "{view}");
    assert_eq!(view["approval_page"], Value::Null, "{view}");
}

#[tokio::test]
async fn missing_or_incompatible_statement_blocks() {
    let missing = scene(Previous::ObservedHealthy).await;
    missing.close_finding().await;
    assert_blocked(&missing, "compatibility_unknown").await;

    for (key, value) in [
        ("migrations_added", json!(1)),
        ("infisical_compatible", json!(false)),
    ] {
        let scene = scene(Previous::ObservedHealthy).await;
        scene.close_finding().await;
        let mut body = statement();
        body["to_source_sha"] = json!(olympus_testkit::release::release_source_sha());
        body[key] = value;
        scene.record(&body).await;
        assert_blocked(&scene, "incompatible_migration").await;
    }
}

#[tokio::test]
async fn unknown_observation_blocks_unknown_cause() {
    let scene = scene(Previous::Unobserved).await;
    scene.close_unknown().await;
    scene.record(&statement()).await;
    assert_blocked(&scene, "unknown_cause").await;
}

#[tokio::test]
async fn no_previous_digest_blocks() {
    let absent = scene(Previous::Absent).await;
    absent.close_finding().await;
    absent.record(&statement()).await;
    assert_blocked(&absent, "no_known_good_digest").await;

    // Never observed healthy and nothing stated: the previous digest is not known to be good.
    let unobserved = scene(Previous::Unobserved).await;
    unobserved.close_finding().await;
    assert_blocked(&unobserved, "no_known_good_digest").await;
    // A statement about another digest proves nothing about the previous one.
    let mut other = statement();
    other["to_digest"] = json!(olympus_testkit::release::release_digest('3'));
    unobserved.record(&other).await;
    assert_blocked(&unobserved, "no_known_good_digest").await;
}

#[tokio::test]
async fn healthy_or_replaced_rollout_has_no_rollback() {
    let healthy = scene(Previous::Unobserved).await;
    healthy.record(&statement()).await;
    healthy.close_healthy(healthy.run, &current()).await;
    assert_eq!(healthy.prepare().await, 0);
    assert_eq!(healthy.rollback(healthy.run).await, Value::Null);

    let replaced = scene(Previous::Unobserved).await;
    replaced.record(&statement()).await;
    replaced.close_finding().await;
    replaced
        .set_live_digest(&olympus_testkit::release::release_digest('3'))
        .await;
    assert_eq!(replaced.prepare().await, 0);
    assert_eq!(replaced.rollback(replaced.run).await, Value::Null);
    assert_eq!(replaced.count("release_rollback").await, 0);
    assert_ne!(current(), previous());
}

#[tokio::test]
async fn rollback_step_is_a_rollback_inbox_item() {
    let (scene, run, _) = proposed().await;
    let (status, body) = scene.get("/api/v1/inbox").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let items = body["items"].as_array().expect("items");
    let found: Vec<&Value> = items
        .iter()
        .filter(|item| item["run_id"] == json!(run))
        .collect();
    let [item] = found.as_slice() else {
        panic!("one item of the rollback run: {items:?}");
    };
    assert_eq!(item["kind"], "rollback_approval", "{item}");
    assert_eq!(item["actions"], json!(["open_portal_approval"]), "{item}");
}
