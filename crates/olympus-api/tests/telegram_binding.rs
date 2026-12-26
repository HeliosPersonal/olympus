//! Binding and revoking the owner's Telegram identity (owner-channel T2, AC-02).

#[path = "telegram_binding/support.rs"]
mod support;

use std::sync::atomic::Ordering;

use axum::http::StatusCode;
use chrono::{DateTime, Duration};
use olympus_app::owner_channel::{InboundOutcome, Sender};
use olympus_domain::{
    clock::Clock,
    owner_channel::{BindingState, InboundKind, link_code_hash, token::mint_owner_channel_token},
};
use olympus_testkit::owner_channel::{
    insert_binding, insert_observer, session_for, update_group_message, update_message,
};
use serde_json::{Value, json};
use support::*;
use uuid::Uuid;

const BINDING: &str = "/api/v1/owner-channel/binding";
const CODE: &str = "/api/v1/owner-channel/binding/code";
const UPDATES: &str = "/api/v1/owner-channel/updates";

#[tokio::test]
async fn code_is_random_single_use_and_hashed() {
    let world = setup().await;
    let session = world.owner_session().await;
    let mut codes = Vec::new();
    for _ in 0..2 {
        let (status, body) = world.portal(&session, "POST", CODE).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        assert_eq!(body["start_url"], Value::Null);
        let expires =
            DateTime::parse_from_rfc3339(body["expires_at"].as_str().expect("expires_at"))
                .expect("RFC 3339");
        assert_eq!(expires, world.clock.now() + Duration::seconds(600));
        codes.push(body["code"].as_str().expect("code").to_owned());
    }
    assert_ne!(codes[0], codes[1]);
    for code in &codes {
        assert_eq!(code.len(), 22, "{code}");
        assert!(
            code.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'),
            "{code}"
        );
        let hashed: i64 = within(
            sqlx::query_scalar(
                "SELECT count(*) FROM olympus.telegram_link_code WHERE code_hash = sha256(convert_to($1, 'UTF8'))",
            )
            .bind(code)
            .fetch_one(&world.db.admin),
        )
        .await
        .expect("hashed row");
        assert_eq!(hashed, 1);
        let plain: i64 = within(
            sqlx::query_scalar(
                "SELECT (SELECT count(*) FROM olympus.telegram_link_code t WHERE strpos(t::text, $1) > 0) + (SELECT count(*) FROM olympus.audit_event a WHERE strpos(a::text, $1) > 0)",
            )
            .bind(code)
            .fetch_one(&world.db.admin),
        )
        .await
        .expect("plain code search");
        assert_eq!(plain, 0, "the code itself is stored");
    }
}

#[tokio::test]
async fn code_expires_after_ten_minutes() {
    let world = setup().await;
    let first = world.issue().await;
    world.clock.advance(Duration::seconds(599));
    world.start(1, USER, &first, BINDING_REQUESTED).await;
    assert_eq!(world.code_marks(&first).await, (true, false));
    world
        .expect_reply(&update_message(2, USER, USER, "/unlink"), UNLINKED)
        .await;

    let second = world.issue().await;
    world.clock.advance(Duration::seconds(600));
    world.start(3, USER, &second, CODE_INVALID).await;
    assert_eq!(world.code_marks(&second).await, (false, false));
    assert_eq!(world.count("telegram_binding").await, 1);
}

#[tokio::test]
async fn code_cannot_be_reused() {
    let world = setup().await;
    let code = world.issue().await;
    world.start(1, USER, &code, BINDING_REQUESTED).await;
    assert_eq!(world.code_marks(&code).await, (true, false));
    // Unlinked first, so that only the used code can refuse the second redeem.
    world
        .expect_reply(&update_message(2, USER, USER, "/unlink"), UNLINKED)
        .await;
    world.start(3, USER, &code, CODE_INVALID).await;
    assert_eq!(world.count("telegram_binding").await, 1);
}

#[tokio::test]
async fn new_code_supersedes_previous() {
    let world = setup().await;
    let first = world.issue().await;
    let second = world.issue().await;
    assert_eq!(world.code_marks(&first).await, (false, true));
    assert_eq!(world.code_marks(&second).await, (false, false));
    world.start(1, USER, &first, CODE_INVALID).await;
    assert_eq!(world.count("telegram_binding").await, 0);
    world.start(2, USER, &second, BINDING_REQUESTED).await;
    assert_eq!(world.code_marks(&second).await, (true, false));
}

#[tokio::test]
async fn start_with_valid_code_creates_pending_binding() {
    let world = setup().await;
    let code = world.issue().await;
    let update = update_message(41, USER, OTHER_USER, &format!("/start {code}"));
    world.expect_reply(&update, BINDING_REQUESTED).await;

    assert_eq!(world.count("telegram_binding").await, 1);
    let id: Uuid = within(
        sqlx::query_scalar("SELECT id FROM olympus.telegram_binding").fetch_one(&world.db.admin),
    )
    .await
    .expect("binding id");
    let row = world.binding_row(id).await;
    assert_eq!(row["state"], "pending");
    assert_eq!(row["telegram_user_id"], USER);
    assert_eq!(row["chat_id"], OTHER_USER);
    assert_eq!(row["confirmed_at"], Value::Null);
    assert_eq!(
        world.audits("telegram.binding.requested").await,
        vec![(
            "machine:owner-channel".to_owned(),
            json!({"binding_id": id, "telegram_user_id": USER, "update_id": 41})
        )]
    );
}

#[tokio::test]
async fn foreign_code_is_rejected() {
    let world = setup().await;
    let code = world.issue().await;
    world
        .start(1, USER, "AAAAAAAAAAAAAAAAAAAAAA", CODE_INVALID)
        .await;
    let wrong_length = format!("/start {}", &code[..21]);
    world
        .expect_ignored(&update_message(2, USER, USER, &wrong_length))
        .await;
    let wrong_alphabet = format!("/start {}+", &code[..21]);
    world
        .expect_ignored(&update_message(3, USER, USER, &wrong_alphabet))
        .await;
    assert_eq!(world.count("telegram_binding").await, 0);
    assert_eq!(world.count("audit_event").await, 1);
    assert_eq!(world.audits("telegram.binding.code_issued").await.len(), 1);
}

#[tokio::test]
async fn binding_is_not_active_until_confirmed() {
    let world = setup().await;
    let code = world.issue().await;
    world.start(1, USER, &code, BINDING_REQUESTED).await;
    let update = update_message(2, USER, USER, "/inbox");
    let sender = within(world.handler.resolve_sender(&update))
        .await
        .expect("resolve sender");
    assert!(matches!(sender, Sender::Pending { .. }));
    world.expect_reply(&update, PENDING_CONFIRMATION).await;
    assert_eq!(world.commands.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn confirm_route_activates_binding() {
    let world = setup().await;
    let id = insert_binding(&world.db, world.owner, USER, USER, BindingState::Pending)
        .await
        .0;
    let session = world.owner_session().await;
    let confirm = format!("{BINDING}/{id}/confirm");

    let (status, body) = world
        .request(
            "POST",
            &confirm,
            &[("cookie", &session.cookie), ("origin", ORIGIN)],
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"]["code"], "csrf_failed");
    assert_eq!(world.binding_row(id).await["state"], "pending");

    let (status, body) = world.portal(&session, "POST", &confirm).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["binding"]["state"], "active");
    assert_eq!(world.binding_row(id).await["state"], "active");
    assert_eq!(
        world.audits("telegram.binding.confirmed").await,
        vec![(format!("owner:{}", world.owner), json!({"binding_id": id}))]
    );

    let (status, body) = world.portal(&session, "POST", &confirm).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "binding_not_pending");
}

#[tokio::test]
async fn observer_cannot_issue_confirm_or_revoke() {
    let world = setup().await;
    let id = insert_binding(&world.db, world.owner, USER, USER, BindingState::Pending)
        .await
        .0;
    let observer = insert_observer(&world.db, "observer-sub", &[]).await;
    let session = session_for(&world.db, observer, 0).await;
    for (method, uri) in [
        ("POST", CODE.to_owned()),
        ("GET", BINDING.to_owned()),
        ("POST", format!("{BINDING}/{id}/confirm")),
        ("POST", format!("{BINDING}/{id}/revoke")),
    ] {
        let (status, body) = world.portal(&session, method, &uri).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {uri}: {body}");
        assert_eq!(body["error"]["code"], "forbidden", "{method} {uri}");
    }
    assert_eq!(world.binding_row(id).await["state"], "pending");
    assert_eq!(world.count("telegram_link_code").await, 0);
}

#[tokio::test]
async fn code_of_revoked_member_is_rejected() {
    let world = setup().await;
    let code = world.issue().await;
    within(
        sqlx::query(
            "UPDATE olympus.member SET status = 'revoked', revoked_at = now() WHERE id = $1",
        )
        .bind(world.owner.as_uuid())
        .execute(&world.db.admin),
    )
    .await
    .expect("revoke member");
    world.start(1, USER, &code, CODE_INVALID).await;
    assert_eq!(world.count("telegram_binding").await, 0);
}

#[tokio::test]
async fn second_live_binding_is_impossible() {
    let world = setup().await;
    let first = world.issue().await;
    // `issue_code` supersedes older codes, so the second usable code is written directly.
    let second = "BBBBBBBBBBBBBBBBBBBBBB";
    let now = world.clock.now();
    within(
        sqlx::query("INSERT INTO olympus.telegram_link_code (id, member_id, code_hash, created_at, expires_at) VALUES ($1, $2, $3, $4, $5)")
            .bind(Uuid::now_v7())
            .bind(world.owner.as_uuid())
            .bind(link_code_hash(second).to_vec())
            .bind(now)
            .bind(now + Duration::seconds(600))
            .execute(&world.db.admin),
    )
    .await
    .expect("second code");

    let one = update_message(1, USER, USER, &format!("/start {first}"));
    let two = update_message(2, OTHER_USER, OTHER_USER, &format!("/start {second}"));
    let (a, b) = tokio::join!(world.handle(&one), world.handle(&two));
    let mut texts = Vec::new();
    for outcome in [a, b] {
        let olympus_app::owner_channel::InboundOutcome::Handled(replies) = outcome else {
            panic!("a concurrent redeem was ignored");
        };
        for reply in replies {
            let olympus_domain::owner_channel::Reply::Send { text, .. } = reply else {
                panic!("unexpected reply {reply:?}");
            };
            texts.push(text);
        }
    }
    texts.sort();
    assert_eq!(texts, [BINDING_REQUESTED, CODE_INVALID]);
    assert_eq!(world.count("telegram_binding").await, 1);

    // A redeem while a binding is live is refused.
    let third = world.issue().await;
    world.start(3, 616_161, &third, CODE_INVALID).await;
    assert_eq!(world.count("telegram_binding").await, 1);

    let error = within(
        sqlx::query("INSERT INTO olympus.telegram_binding (id, member_id, telegram_user_id, chat_id, telegram_name, state, created_at, updated_at) VALUES ($1, $2, 1, 1, 'x', 'pending', now(), now())")
            .bind(Uuid::now_v7())
            .bind(world.owner.as_uuid())
            .execute(&world.db.admin),
    )
    .await
    .expect_err("a second live binding was stored");
    assert_eq!(
        error.as_database_error().and_then(|e| e.constraint()),
        Some("telegram_binding_single_live_key")
    );
}

#[tokio::test]
async fn portal_revocation_applies_next_update() {
    let world = setup().await;
    let id = insert_binding(&world.db, world.owner, USER, USER, BindingState::Active)
        .await
        .0;
    let session = world.owner_session().await;
    let (status, body) = world
        .portal(&session, "POST", &format!("{BINDING}/{id}/revoke"))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["binding"]["state"], "revoked");

    let update = update_message(1, USER, USER, "/inbox");
    world.expect_ignored(&update).await;
    let sender = within(world.handler.resolve_sender(&update))
        .await
        .expect("resolve sender");
    assert!(matches!(sender, Sender::Unknown));
    assert_eq!(world.commands.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn unlink_revokes_active_and_pending_binding() {
    let world = setup().await;
    for (state, update_id) in [(BindingState::Active, 10), (BindingState::Pending, 20)] {
        let id = insert_binding(&world.db, world.owner, USER, USER, state)
            .await
            .0;
        world
            .expect_reply(&update_message(update_id, USER, USER, "/unlink"), UNLINKED)
            .await;
        let row = world.binding_row(id).await;
        assert_eq!(row["state"], "revoked");
        assert_eq!(row["revoked_by"], format!("telegram:{update_id}"));
        let audit = world.audits("telegram.binding.revoked").await;
        assert_eq!(
            audit.last().map(|(_, payload)| payload),
            Some(&json!({"binding_id": id, "source": "telegram", "update_id": update_id}))
        );
        world
            .expect_ignored(&update_message(update_id + 1, USER, USER, "/inbox"))
            .await;
    }
    assert_eq!(world.commands.calls.load(Ordering::SeqCst), 0);
}

const TOUCHED: [&str; 4] = [
    "telegram_link_code",
    "telegram_binding",
    "audit_event",
    "execution_history",
];

async fn row_counts(world: &World) -> Vec<i64> {
    let mut counts = Vec::new();
    for table in TOUCHED {
        counts.push(world.count(table).await);
    }
    counts
}

#[tokio::test]
async fn unknown_sender_is_ignored_without_side_effects() {
    let world = setup().await;
    let id = insert_binding(&world.db, world.owner, USER, USER, BindingState::Active)
        .await
        .0;
    let before = (row_counts(&world).await, world.binding_row(id).await);
    for (update_id, text) in [(1, "/inbox"), (2, "/start"), (3, "/unlink")] {
        world
            .expect_ignored(&update_message(update_id, OTHER_USER, OTHER_USER, text))
            .await;
    }
    let mut callback = update_message(4, OTHER_USER, OTHER_USER, "");
    callback.kind = InboundKind::CallbackQuery;
    callback.text = None;
    callback.callback_data = Some("x".into());
    callback.callback_query_id = Some("q1".into());
    world.expect_ignored(&callback).await;
    assert_eq!(
        (row_counts(&world).await, world.binding_row(id).await),
        before
    );
    assert_eq!(world.commands.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn group_chat_is_ignored() {
    let world = setup().await;
    let id = insert_binding(&world.db, world.owner, USER, USER, BindingState::Active)
        .await
        .0;
    let before = (row_counts(&world).await, world.binding_row(id).await);
    for (update_id, chat_type) in [(1, "group"), (3, "supergroup")] {
        for (offset, text) in [(0, "/inbox"), (1, "/unlink")] {
            let mut update = update_group_message(update_id + offset, USER, -100_500, text);
            update.chat_type = chat_type.into();
            world.expect_ignored(&update).await;
        }
    }
    assert_eq!(
        (row_counts(&world).await, world.binding_row(id).await),
        before
    );
    assert_eq!(world.commands.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn wrong_chat_for_bound_user_is_ignored() {
    let world = setup().await;
    let id = insert_binding(&world.db, world.owner, USER, USER, BindingState::Active)
        .await
        .0;
    let before = (row_counts(&world).await, world.binding_row(id).await);
    for (update_id, text) in [(1, "/inbox"), (2, "/unlink")] {
        world
            .expect_ignored(&update_message(update_id, USER, OTHER_USER, text))
            .await;
    }
    assert_eq!(
        (row_counts(&world).await, world.binding_row(id).await),
        before
    );
    assert_eq!(world.commands.calls.load(Ordering::SeqCst), 0);
}

fn update_body(text: &str) -> Value {
    json!({
        "update_id": 7, "kind": "message", "from_user_id": USER, "chat_id": USER,
        "chat_type": "private", "text": text, "display_name": "Olena Test",
        "callback_data": null, "callback_query_id": null, "message_id": 7,
        "reply_to_message_id": null, "date": 1_800_000_000
    })
}

#[tokio::test]
async fn owner_channel_token_rules() {
    let world = setup().await;
    let now = world.clock.now();
    let valid = mint_owner_channel_token(&KEY, now + Duration::seconds(60));
    let signature = valid.rfind('.').expect("signature separator") + 1;
    let mut tampered = valid.clone();
    let other = if &valid[signature..=signature] == "A" {
        "B"
    } else {
        "A"
    };
    tampered.replace_range(signature..=signature, other);
    let body = update_body("/inbox");

    for (case, token) in [
        (
            "expired",
            mint_owner_channel_token(&KEY, now - Duration::seconds(1)),
        ),
        (
            "too long",
            mint_owner_channel_token(&KEY, now + Duration::seconds(361)),
        ),
        ("tampered", tampered),
        (
            "wrong key",
            mint_owner_channel_token(&[8; 32], now + Duration::seconds(60)),
        ),
    ] {
        let bearer = format!("Bearer {token}");
        let (status, answer) = world
            .request("POST", UPDATES, &[("authorization", &bearer)], Some(&body))
            .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{case}: {answer}");
        assert_eq!(answer["error"]["code"], "invalid_token", "{case}");
    }

    let session = world.owner_session().await;
    let (status, answer) = world
        .request("POST", UPDATES, &[("cookie", &session.cookie)], Some(&body))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    assert_eq!(answer["error"]["code"], "machine_credential_required");

    let bearer = format!("Bearer {valid}");
    let decision = format!(
        "/api/v1/projects/{}/runs/{}/steps/approval/decision",
        Uuid::now_v7(),
        Uuid::now_v7()
    );
    let decide = json!({"decision": "approved", "subject": {}});
    for (method, uri, sent) in [
        ("GET", "/api/v1/inbox", None),
        ("POST", decision.as_str(), Some(&decide)),
    ] {
        let (status, answer) = world
            .request(method, uri, &[("authorization", &bearer)], sent)
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri}: {answer}");
        assert_eq!(answer["error"]["code"], "forbidden", "{uri}");
    }

    let (status, answer) = world
        .request_with_key(
            false,
            "POST",
            UPDATES,
            &[("authorization", &bearer)],
            Some(&body),
        )
        .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{answer}");
    assert_eq!(answer["error"]["code"], "owner_channel_not_configured");
}

#[tokio::test]
async fn updates_route_returns_replies() {
    let world = setup().await;
    let code = world.issue().await;
    let token = mint_owner_channel_token(&KEY, world.clock.now() + Duration::seconds(60));
    let bearer = format!("Bearer {token}");
    let body = update_body(&format!("/start {code}"));
    let (status, answer) = world
        .request("POST", UPDATES, &[("authorization", &bearer)], Some(&body))
        .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["update_id"], 7);
    assert_eq!(answer["outcome"], "handled");
    let replies = answer["replies"].as_array().expect("replies");
    assert_eq!(replies.len(), 1, "{answer}");
    assert_eq!(replies[0]["op"], "send");
    assert_eq!(replies[0]["chat_id"], USER);
    assert_eq!(replies[0]["text"], BINDING_REQUESTED);
}

#[tokio::test]
async fn start_in_group_chat_leaves_the_code_unused() {
    let world = setup().await;
    let code = world.issue().await;
    let before = row_counts(&world).await;
    for (update_id, chat_type) in [(1, "group"), (2, "supergroup")] {
        let mut update = update_group_message(update_id, USER, -100_500, &format!("/start {code}"));
        update.chat_type = chat_type.into();
        world.expect_ignored(&update).await;
    }
    assert_eq!(row_counts(&world).await, before);
    assert_eq!(world.count("telegram_binding").await, 0);
    assert_eq!(world.code_marks(&code).await, (false, false));
}

#[tokio::test]
async fn owner_who_lost_ownership_is_ignored() {
    let world = setup().await;
    let id = insert_binding(&world.db, world.owner, USER, USER, BindingState::Active)
        .await
        .0;
    let InboundOutcome::Handled(_) = world.handle(&update_message(1, USER, USER, "/inbox")).await
    else {
        panic!("the active owner's /inbox was ignored");
    };
    assert_eq!(world.commands.calls.load(Ordering::SeqCst), 1);

    let before = (row_counts(&world).await, world.binding_row(id).await);
    for (update_id, change) in [
        (10, "role = 'observer'"),
        (20, "role = 'owner', status = 'revoked', revoked_at = now()"),
    ] {
        within(
            sqlx::query(&format!("UPDATE olympus.member SET {change} WHERE id = $1"))
                .bind(world.owner.as_uuid())
                .execute(&world.db.admin),
        )
        .await
        .expect("change member");
        for (offset, text) in [(0, "/inbox"), (1, "/unlink")] {
            world
                .expect_ignored(&update_message(update_id + offset, USER, USER, text))
                .await;
        }
    }
    assert_eq!(
        (row_counts(&world).await, world.binding_row(id).await),
        before
    );
    assert_eq!(world.commands.calls.load(Ordering::SeqCst), 1);
}
