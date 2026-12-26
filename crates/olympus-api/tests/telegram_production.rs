//! Production decisions sent as portal links (owner-channel T6, AC-06).

// The world of the command cases is shared; these cases do not use all of it.
#[allow(dead_code)]
#[path = "telegram_commands/support.rs"]
mod support;

use olympus_app::owner_channel::OutboxProjector;
use olympus_domain::{
    ids::{ProjectId, RunId},
    owner_channel::{CommandReply, Locale, Msg, Reply, ReplyButton, render, render_command},
};
use olympus_postgres::outbox::PgOutbox;
use olympus_testkit::{
    owner_channel::{session_for, timeless_preferences, update_message},
    release::{
        advance_to_approval, candidate_subject, release_digest, release_project,
        release_source_sha, seed_qualified_candidate, seed_release_target, start_release_run,
    },
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::*;

const TARGET: &str = "constant-learning-production";

/// A run whose `approval` step waits and which has a qualified candidate.
struct Release {
    world: World,
    project: ProjectId,
    run: RunId,
    step: Uuid,
}

async fn release() -> Release {
    let world = setup().await;
    timeless_preferences(&world.db, world.owner).await;
    let project = within(release_project(
        &world.db,
        &world.clock,
        "constant-learning",
    ))
    .await;
    within(seed_release_target(&world.db, project)).await;
    let run = within(start_release_run(&world.db, &world.clock, project, "REL-1")).await;
    within(advance_to_approval(&world.db, &world.clock, run)).await;
    within(seed_qualified_candidate(
        &world.db.app,
        &world.db.admin,
        world.clock.clone(),
        project,
        run,
        &release_digest('1'),
    ))
    .await;
    let step = within(
        sqlx::query_scalar(
            "SELECT id FROM olympus.step WHERE run_id = $1 AND node_key = 'approval'",
        )
        .bind(run.as_uuid())
        .fetch_one(&world.db.admin),
    )
    .await
    .expect("approval step");
    Release {
        world,
        project,
        run,
        step,
    }
}

/// Projects the outbox, claims it and returns the outbox id and operations of each message of
/// `kind`.
async fn claimed(world: &World, kind: &str) -> Vec<(String, Vec<Reply>)> {
    let outbox = PgOutbox::new(world.db.app.clone(), world.clock.clone());
    within(outbox.project()).await.expect("project");
    let (status, body) = world
        .gateway(
            "/api/v1/owner-channel/outbox/claim",
            json!({"limit":20,"lease_ms":30000}),
        )
        .await;
    assert_eq!(status.as_u16(), 200, "{body}");
    let mut found = Vec::new();
    for message in body["messages"].as_array().expect("messages") {
        let id = message["outbox_id"].as_str().expect("outbox id");
        let stored = world
            .json(&format!(
                "SELECT to_jsonb(kind::text) FROM olympus.outbox WHERE id = '{id}'"
            ))
            .await
            .remove(0);
        if stored == kind {
            let ops = serde_json::from_value(message["ops"].clone()).expect("ops");
            found.push((id.to_owned(), ops));
        }
    }
    found
}

/// The id, text and buttons of the only claimed `Send` of `kind`.
async fn only_send(world: &World, kind: &str) -> (String, String, Vec<Vec<ReplyButton>>) {
    let mut found = claimed(world, kind).await;
    assert_eq!(found.len(), 1, "one {kind}: {found:?}");
    let (id, mut ops) = found.remove(0);
    assert_eq!(ops.len(), 1, "{ops:?}");
    match ops.remove(0) {
        Reply::Send { text, buttons, .. } => (id, text, buttons),
        other => panic!("not a send: {other:?}"),
    }
}

fn link(text: &str, url: String) -> Vec<Vec<ReplyButton>> {
    vec![vec![ReplyButton::Url {
        text: text.to_owned(),
        url,
    }]]
}

/// Every row that a bot path must leave alone, and the two decision tables stay empty.
async fn untouched(release: &Release) -> Vec<Value> {
    let world = &release.world;
    assert_eq!(world.count("SELECT count(*) FROM olympus.signal").await, 0);
    assert_eq!(
        world.count("SELECT count(*) FROM olympus.approval").await,
        0
    );
    let statuses = world
        .json(&format!(
            "SELECT jsonb_build_object('node', node_key, 'status', status) FROM olympus.step WHERE run_id = '{}' AND node_key IN ('approval', 'deploy') ORDER BY node_key",
            release.run.0
        ))
        .await;
    assert_eq!(
        statuses,
        [
            json!({"node":"approval","status":"waiting"}),
            json!({"node":"deploy","status":"pending"})
        ]
    );
    let mut rows = Vec::new();
    for table in ["run", "step", "execution_history"] {
        rows.extend(
            world
                .json(&format!(
                    "SELECT to_jsonb(t) FROM olympus.{table} t ORDER BY id"
                ))
                .await,
        );
    }
    rows
}

#[tokio::test]
async fn claimed_production_message_shows_the_candidate() {
    let release = release().await;
    let (_, text, _) = only_send(&release.world, "production_decision").await;
    assert_eq!(
        text,
        format!(
            "Production approval needed · REL-1\nRelease task\nTarget: {TARGET}\nImage: {}\nSource: {}\nEvidence: passed",
            "1".repeat(12),
            release_source_sha()
        )
    );
}

#[tokio::test]
async fn claimed_production_message_has_one_approval_button() {
    let release = release().await;
    let (_, _, buttons) = only_send(&release.world, "production_decision").await;
    let url = format!(
        "{ORIGIN}/#approval/{}/{}/approval",
        release.project.0, release.run.0
    );
    assert_eq!(buttons, link("Open approval page", url));
}

#[tokio::test]
async fn rollback_message_links_to_its_inbox_item() {
    let world = setup().await;
    timeless_preferences(&world.db, world.owner).await;
    let run = world.run("T-1", "Broken release", "running", None).await;
    let step = world.step(&run, "back", "human", "waiting").await;
    let (_, text, buttons) = only_send(&world, "rollback_decision").await;
    assert_eq!(text, "Rollback approval needed · T-1\nBroken release");
    let url = format!("{ORIGIN}/#inbox/step:{step}");
    assert_eq!(buttons, link("Open in Olympus", url));
}

#[tokio::test]
async fn portal_approval_edits_the_message() {
    let release = release().await;
    let world = &release.world;
    let (id, _, _) = only_send(world, "production_decision").await;
    let (status, body) = world
        .gateway(
            &format!("/api/v1/owner-channel/outbox/{id}/result"),
            json!({"outcome":"delivered","sent":[{"op_index":0,"chat_id":USER,"message_id":PRESSED}]}),
        )
        .await;
    assert_eq!(status.as_u16(), 204, "{body}");

    let owner = session_for(&world.db, world.owner, 0).await;
    let subject = within(candidate_subject(
        &world.db.app,
        world.clock.clone(),
        release.project,
        release.run,
    ))
    .await;
    let (status, body) = world
        .portal(
            &owner,
            "POST",
            &format!(
                "/api/v1/projects/{}/runs/{}/steps/approval/decision",
                release.project.0, release.run.0
            ),
            Some(json!({"decision":"approved","subject":subject,"comment":""})),
        )
        .await;
    assert_eq!(
        (status.as_u16(), &body["status"]),
        (200, &json!("recorded")),
        "{body}"
    );

    let resolved = claimed(world, "decision_resolved").await;
    let [(_, ops)] = resolved.as_slice() else {
        panic!("one resolution of step {}: {resolved:?}", release.step);
    };
    let [
        Reply::Edit {
            message_id,
            text,
            buttons,
            ..
        },
    ] = ops.as_slice()
    else {
        panic!("one edit: {ops:?}");
    };
    assert_eq!(*message_id, PRESSED);
    assert!(text.contains("approved"), "{text}");
    assert!(text.contains("via portal"), "{text}");
    assert!(buttons.is_empty(), "{buttons:?}");
}

#[tokio::test]
async fn commands_and_replies_change_nothing() {
    let release = release().await;
    let world = &release.world;
    only_send(world, "production_decision").await;
    let before = untouched(&release).await;

    let unknown = render(&Msg::UnknownCommand, Locale::En);
    for command in ["/approve", "/deploy", "/rollback", "/approve@olympus_bot"] {
        assert_eq!(world.ask(command).await, unknown, "{command}");
    }
    let portal_only = render_command(&CommandReply::PortalOnly, Locale::En);
    for answer in ["yes", "approve"] {
        let mut update = update_message(world.update_id(), USER, USER, answer);
        update.reply_to_message_id = Some(PRESSED);
        let (status, body) = world
            .gateway(
                "/api/v1/owner-channel/updates",
                serde_json::to_value(&update).expect("update"),
            )
            .await;
        assert_eq!(status.as_u16(), 200, "{body}");
        let replies: Vec<Reply> = serde_json::from_value(body["replies"].clone()).expect("replies");
        assert_eq!(
            texts(&replies),
            std::slice::from_ref(&portal_only),
            "{answer}"
        );
    }
    assert_eq!(untouched(&release).await, before);
}

#[tokio::test]
async fn crafted_callbacks_are_rejected_and_audited() {
    let release = release().await;
    let world = &release.world;
    let before = untouched(&release).await;
    let unknown = render_command(&CommandReply::UnknownButton, Locale::En);
    let audits = "SELECT payload - 'update_id' FROM olympus.audit_event WHERE event_name = 'telegram.command.executed'";
    assert!(world.json(audits).await.is_empty(), "fixture");

    let random = olympus_testkit::new_id().simple().to_string();
    assert_eq!(random.len(), 32);
    let crafted = [
        format!("approve:{}", release.step),
        "deploy".to_owned(),
        "rollback:1".to_owned(),
        "x".to_owned(),
        random,
    ];
    for (pressed, data) in crafted.iter().enumerate() {
        let replies = world.press(data).await;
        let [
            Reply::AnswerCallback {
                text, show_alert, ..
            },
        ] = replies.as_slice()
        else {
            panic!("only an alert for {data:?}: {replies:?}");
        };
        assert_eq!(
            (text.as_deref(), *show_alert),
            (Some(unknown.as_str()), true),
            "{data:?}"
        );
        // The exact payload, so that no part of the callback data is stored.
        let expected = json!({"schema_version":1,"channel":"telegram","command":"callback",
            "target":null,"outcome":"unknown_button"});
        assert_eq!(
            world.json(audits).await,
            vec![expected; pressed + 1],
            "{data:?}"
        );
    }
    assert_eq!(untouched(&release).await, before);
}
