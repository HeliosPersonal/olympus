//! The fresh owner approval of a prepared rollback, on the unchanged view and decision routes.

use axum::http::StatusCode;
use chrono::Duration;
use olympus_app::release::approval::{ClaimRequest, ReleaseApproval};
use olympus_domain::ids::RunId;
use olympus_postgres::release::PgReleaseApproval;
use olympus_testkit::{
    owner_channel::TestSession,
    release::{claim_request, deploy_caller, release_digest},
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::scene::{Scene, TARGET, current, previous, previous_sha, proposed};

/// The four values the owner approves.
fn subject(statement: Uuid) -> Value {
    json!({"target":TARGET,"image_digest":previous(),"source_sha":previous_sha(),
        "verification_revision":statement.to_string()})
}

async fn view(scene: &Scene, run: RunId) -> Value {
    let uri = format!(
        "/api/v1/projects/{}/runs/{run}/approval/approval",
        scene.project
    );
    let (status, value) = scene.get(&uri).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    value["approval"].clone()
}

async fn decide(
    scene: &Scene,
    session: &TestSession,
    run: RunId,
    subject: &Value,
) -> (StatusCode, Value) {
    let uri = format!(
        "/api/v1/projects/{}/runs/{run}/steps/approval/decision",
        scene.project
    );
    let body = json!({"decision":"approved","subject":subject,"comment":""});
    scene.post(session, &uri, &body).await
}

/// No signal, release record or operation of the rollback run exists.
async fn assert_nothing_approved(scene: &Scene, run: RunId) {
    for table in ["signal", "release_approval", "operation"] {
        assert_eq!(scene.count_of(table, run).await, 0, "{table}");
    }
}

#[tokio::test]
async fn rollback_decision_needs_a_fresh_owner() {
    let (scene, run, statement) = proposed().await;
    let owner = scene.session("owner").await;
    let observer = scene.session("observer").await;

    let (status, body) = decide(&scene, &observer, run, &subject(statement)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    scene.world.clock.advance(Duration::seconds(601));
    let (status, body) = decide(&scene, &owner, run, &subject(statement)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    assert_eq!(body["error"]["code"], "reauth_required", "{body}");
    assert_nothing_approved(&scene, run).await;

    scene.world.clock.advance(Duration::seconds(-2));
    let (status, body) = decide(&scene, &owner, run, &subject(statement)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "recorded", "{body}");
}

#[tokio::test]
async fn rollback_decision_binds_without_candidate() {
    let (scene, run, statement) = proposed().await;
    let before = view(&scene, run).await;
    assert_eq!(before["state"], "ready_for_approval", "{before}");
    assert_eq!(before["subject"], subject(statement));
    assert_eq!(before["verdict"], json!({"qualified":true,"reasons":[]}));
    assert_eq!(
        before["rollback"],
        json!({"from_digest":current(),"migrations_added":0,"infisical_compatible":true})
    );
    let deploy = view(&scene, scene.run).await;
    assert_eq!(deploy.get("rollback"), None, "{deploy}");

    let owner = scene.session("owner").await;
    let (status, body) = decide(&scene, &owner, run, &subject(statement)).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let rows = scene
        .world
        .json(&format!(
            "SELECT to_jsonb(ra) FROM olympus.release_approval ra WHERE run_id = '{run}'"
        ))
        .await;
    let [row] = rows.as_slice() else {
        panic!("one release approval: {rows:?}");
    };
    assert_eq!(row["action"], "rollback", "{row}");
    assert_eq!(row["candidate_id"], Value::Null, "{row}");
    assert_eq!(row["target"], TARGET);
    assert_eq!(row["image_digest"], previous());
    assert_eq!(row["source_sha"], previous_sha());
    assert_eq!(row["target_revision"], current());
    assert_eq!(row["verification_revision"], statement.to_string());
    let key = format!("{run}:deploy:0");
    assert_eq!(row["operation_key"], key);

    let approved = view(&scene, run).await;
    assert_eq!(approved["state"], "approved", "{approved}");
    assert_eq!(approved["subject"], subject(statement));
    assert_eq!(approved["operation"], json!({"key":key,"state":"reserved"}));
    assert_eq!(approved["rollback"], before["rollback"]);

    let approval: Uuid = row["approval_id"]
        .as_str()
        .and_then(|id| id.parse().ok())
        .expect("approval id");
    let port = PgReleaseApproval::new(scene.world.db.app.clone(), scene.world.clock.clone());
    let request = ClaimRequest {
        live_digest: Some(current()),
        ..claim_request(approval, &subject(statement), "900")
    };
    let claimed = port
        .claim(&deploy_caller(scene.project), request)
        .await
        .expect("claim the rollback");
    assert_eq!(claimed.action, "rollback");
    assert_eq!(claimed.operation_key, key);
    assert_eq!(claimed.image_digest, previous());
}

#[tokio::test]
async fn rollback_decision_refuses_other_subject_or_replaced_target() {
    let (scene, run, statement) = proposed().await;
    let owner = scene.session("owner").await;
    for (key, value) in [
        ("image_digest", release_digest('9')),
        ("source_sha", "c".repeat(40)),
        ("verification_revision", Uuid::nil().to_string()),
    ] {
        let mut other = subject(statement);
        other[key] = json!(value);
        let (status, body) = decide(&scene, &owner, run, &other).await;
        assert_eq!(status, StatusCode::CONFLICT, "{key} {body}");
        assert_eq!(body["error"]["code"], "approval_subject_mismatch", "{body}");
    }
    assert_nothing_approved(&scene, run).await;

    scene.set_live_digest(&release_digest('3')).await;
    let (status, body) = decide(&scene, &owner, run, &subject(statement)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "candidate_stale_target", "{body}");
    assert_nothing_approved(&scene, run).await;
    let replaced = view(&scene, run).await;
    assert_eq!(replaced["state"], "superseded", "{replaced}");
}
