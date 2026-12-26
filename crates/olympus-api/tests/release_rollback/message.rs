//! The Telegram message of a prepared rollback.

use olympus_app::owner_channel::OutboxProjector;
use olympus_domain::owner_channel::{Reply, ReplyButton};
use olympus_postgres::outbox::PgOutbox;
use olympus_testkit::owner_channel::timeless_preferences;
use serde_json::json;

use crate::{
    scene::{TARGET, previous_sha, proposed},
    support::{ORIGIN, within},
};

#[tokio::test]
async fn rollback_message_has_four_facts_and_the_approval_link() {
    let (scene, run, _) = proposed().await;
    let world = &scene.world;
    timeless_preferences(&world.db, world.owner).await;
    let outbox = PgOutbox::new(world.db.app.clone(), world.clock.clone());
    within(outbox.project()).await.expect("project");
    let (status, body) = world
        .gateway(
            "/api/v1/owner-channel/outbox/claim",
            json!({"limit":20,"lease_ms":30000}),
        )
        .await;
    assert_eq!(status.as_u16(), 200, "{body}");
    let ids = world
        .json("SELECT to_jsonb(id) FROM olympus.outbox WHERE kind::text = 'rollback_decision'")
        .await;
    let [id] = ids.as_slice() else {
        panic!("one rollback decision: {ids:?}");
    };
    let message = body["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .find(|message| message["outbox_id"] == *id)
        .unwrap_or_else(|| panic!("the rollback decision is not claimed: {body}"));
    let mut ops: Vec<Reply> = serde_json::from_value(message["ops"].clone()).expect("ops");
    assert_eq!(ops.len(), 1, "{ops:?}");
    let Reply::Send { text, buttons, .. } = ops.remove(0) else {
        panic!("not a send: {body}");
    };
    let key = world
        .json(&format!(
            "SELECT to_jsonb(t.task_key) FROM olympus.run r JOIN olympus.task t ON t.id = r.task_id WHERE r.id = '{run}'"
        ))
        .await
        .remove(0);
    assert_eq!(
        text,
        format!(
            "Rollback approval needed · {}\nRollback: {TARGET} generation 7\nTarget: {TARGET}\nImage: {}\nSource: {}\nEvidence: passed",
            key.as_str().expect("task key"),
            "2".repeat(12),
            previous_sha()
        )
    );
    let url = format!("{ORIGIN}/#approval/{}/{run}/approval", scene.project);
    assert_eq!(
        buttons,
        vec![vec![ReplyButton::Url {
            text: "Open approval page".to_owned(),
            url,
        }]]
    );
}
