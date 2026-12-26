//! The owner's compatibility statement and the two tables of a rollback.

use axum::http::StatusCode;
use olympus_postgres::storage::schema::APPEND_ONLY_TABLES;
use serde_json::{Value, json};

use crate::scene::{Previous, TARGET, current, scene, statement};

fn with(key: &str, value: impl Into<Value>) -> Value {
    let mut body = statement();
    body[key] = value.into();
    body
}

#[tokio::test]
async fn statement_route_records_replays_and_conflicts() {
    let scene = scene(Previous::Unobserved).await;
    let owner = scene.session("owner").await;
    let observer = scene.session("observer").await;
    let uri = scene.statement_uri(TARGET);

    let (status, body) = scene.post(&observer, &uri, &statement()).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"]["code"], "forbidden", "{body}");
    let forged = olympus_testkit::owner_channel::TestSession {
        cookie: owner.cookie.clone(),
        csrf_token: "forged".into(),
    };
    let (status, body) = scene.post(&forged, &uri, &statement()).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"]["code"], "csrf_failed", "{body}");
    let (status, body) = scene
        .post(&owner, &scene.statement_uri("no-such-target"), &statement())
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"]["code"], "target_not_found", "{body}");

    let mut unknown_field = statement();
    unknown_field["recorded_by"] = json!("someone");
    let invalid = [
        unknown_field,
        with("to_digest", current()),
        with("to_digest", "sha256:abc"),
        with("to_source_sha", "main"),
        with("migrations_added", -1),
        with("evidence", ""),
        with("evidence", "x".repeat(501)),
    ];
    for body in invalid {
        let (status, value) = scene.post(&owner, &uri, &body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body} {value}");
        assert_eq!(value["error"]["code"], "invalid_request", "{body}");
    }

    let (status, body) = scene.post(&owner, &uri, &statement()).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert!(body["id"].is_string(), "{body}");
    let (status, body) = scene.post(&owner, &uri, &statement()).await;
    assert_eq!(
        (status, body),
        (StatusCode::OK, json!({"status":"duplicate"}))
    );
    for body in [
        with("evidence", "another text"),
        with("migrations_added", 1),
        with("infisical_compatible", false),
        with("to_source_sha", "c".repeat(40)),
    ] {
        let (status, value) = scene.post(&owner, &uri, &body).await;
        assert_eq!(status, StatusCode::CONFLICT, "{value}");
        assert_eq!(value["error"]["code"], "statement_conflict", "{value}");
    }
    assert_eq!(scene.count("release_rollback_statement").await, 1);
}

#[tokio::test]
async fn statement_recorded_later_unblocks_at_the_next_prepare() {
    let scene = scene(Previous::ObservedHealthy).await;
    scene.close_finding().await;
    assert_eq!(scene.prepare().await, 0);
    assert_eq!(scene.rollback(scene.run).await["state"], "blocked");

    let built = olympus_testkit::release::release_source_sha();
    scene.record(&with("to_source_sha", built)).await;
    assert_eq!(scene.prepare().await, 1);
    assert_eq!(scene.rollback(scene.run).await["state"], "proposed");
}

#[tokio::test]
async fn rollback_tables_are_append_only() {
    let scene = scene(Previous::Unobserved).await;
    scene.close_finding().await;
    scene.record(&statement()).await;
    assert_eq!(scene.prepare().await, 1);
    for table in ["release_rollback_statement", "release_rollback"] {
        assert!(APPEND_ONLY_TABLES.contains(&table), "{table}");
        assert_eq!(scene.count(table).await, 1, "{table}");
        for sql in [
            format!("UPDATE olympus.{table} SET project_id = project_id"),
            format!("DELETE FROM olympus.{table}"),
        ] {
            let refused = sqlx::query(&sql).execute(&scene.world.db.admin).await;
            assert!(refused.is_err(), "{sql} must be refused");
        }
        assert_eq!(scene.count(table).await, 1, "{table}");
    }
}
