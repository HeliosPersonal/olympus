//! Fixtures for the owner channel: members, Telegram bindings, portal sessions and updates.

use sha2::{Digest, Sha256};

use olympus_domain::owner_channel::{BindingId, BindingState, InboundKind, InboundUpdate};

use crate::TestDb;
use crate::ids::{MemberId, ProjectId, new_id};

/// The display name carried by the updates built here.
pub const DISPLAY_NAME: &str = "Olena Test";

/// A portal session: the `Cookie` header value and the CSRF token.
pub struct TestSession {
    pub cookie: String,
    pub csrf_token: String,
}

async fn insert_member(db: &TestDb, subject: &str, role: &str) -> MemberId {
    let id = MemberId(new_id());
    sqlx::query("INSERT INTO olympus.member (id, issuer, subject, display_name, role) VALUES ($1, 'https://issuer.example', $2, 'Fixture', $3::olympus.member_role)")
        .bind(id.as_uuid())
        .bind(subject)
        .bind(role)
        .execute(&db.admin)
        .await
        .expect("insert member fixture");
    id
}

pub async fn insert_owner(db: &TestDb, subject: &str) -> MemberId {
    insert_member(db, subject, "owner").await
}

pub async fn insert_observer(db: &TestDb, subject: &str, projects: &[ProjectId]) -> MemberId {
    let id = insert_member(db, subject, "observer").await;
    for project in projects {
        sqlx::query("INSERT INTO olympus.project_grant (member_id, project_id) VALUES ($1, $2)")
            .bind(id.as_uuid())
            .bind(project.as_uuid())
            .execute(&db.admin)
            .await
            .expect("insert grant fixture");
    }
    id
}

pub async fn insert_binding(
    db: &TestDb,
    member: MemberId,
    telegram_user_id: i64,
    chat_id: i64,
    state: BindingState,
) -> BindingId {
    let id = new_id();
    let state = match state {
        BindingState::Pending => "pending",
        BindingState::Active => "active",
        BindingState::Revoked => "revoked",
    };
    sqlx::query("INSERT INTO olympus.telegram_binding (id, member_id, telegram_user_id, chat_id, telegram_name, state, created_at, confirmed_at, revoked_at, revoked_by, updated_at) VALUES ($1, $2, $3, $4, $5, $6::olympus.telegram_binding_state, now(), CASE WHEN $6 = 'active' THEN now() END, CASE WHEN $6 = 'revoked' THEN now() END, CASE WHEN $6 = 'revoked' THEN 'fixture' END, now())")
        .bind(id)
        .bind(member.as_uuid())
        .bind(telegram_user_id)
        .bind(chat_id)
        .bind(DISPLAY_NAME)
        .bind(state)
        .execute(&db.admin)
        .await
        .expect("insert binding fixture");
    BindingId(id)
}

/// Inserts a session of `member` whose sign-in happened `auth_age_secs` ago.
pub async fn session_for(db: &TestDb, member: MemberId, auth_age_secs: i64) -> TestSession {
    let token = new_id().simple().to_string();
    let csrf_token = new_id().simple().to_string();
    sqlx::query("INSERT INTO olympus.session (id, token_hash, member_id, csrf_token, auth_time, expires_at) VALUES ($1, $2, $3, $4, now() - $5::bigint * interval '1 second', now() + interval '1 hour')")
        .bind(new_id())
        .bind(Sha256::digest(token.as_bytes()).to_vec())
        .bind(member.as_uuid())
        .bind(&csrf_token)
        .bind(auth_age_secs)
        .execute(&db.admin)
        .await
        .expect("insert session fixture");
    TestSession {
        cookie: format!("olympus_session={token}"),
        csrf_token,
    }
}

fn update(
    update_id: i64,
    user_id: i64,
    chat_id: i64,
    chat_type: &str,
    text: &str,
) -> InboundUpdate {
    InboundUpdate {
        update_id,
        kind: InboundKind::Message,
        from_user_id: user_id,
        chat_id,
        chat_type: chat_type.to_owned(),
        text: Some(text.to_owned()),
        display_name: DISPLAY_NAME.to_owned(),
        callback_data: None,
        callback_query_id: None,
        message_id: Some(update_id),
        reply_to_message_id: None,
        date: 1_800_000_000,
    }
}

/// A text message in a private chat.
pub fn update_message(update_id: i64, user_id: i64, chat_id: i64, text: &str) -> InboundUpdate {
    update(update_id, user_id, chat_id, "private", text)
}

/// A text message in a group; `chat_id` is negative.
pub fn update_group_message(
    update_id: i64,
    user_id: i64,
    chat_id: i64,
    text: &str,
) -> InboundUpdate {
    update(update_id, user_id, chat_id, "group", text)
}

/// A press of an inline button in a private chat; the query id is `cb-<update_id>`.
pub fn update_callback(
    update_id: i64,
    user_id: i64,
    chat_id: i64,
    message_id: i64,
    data: &str,
) -> InboundUpdate {
    InboundUpdate {
        kind: InboundKind::CallbackQuery,
        text: None,
        callback_data: Some(data.to_owned()),
        callback_query_id: Some(format!("cb-{update_id}")),
        message_id: Some(message_id),
        ..update(update_id, user_id, chat_id, "private", "")
    }
}

/// Preferences under which neither quiet hours nor the daily digest depend on the time of day.
pub async fn timeless_preferences(db: &TestDb, member: MemberId) {
    sqlx::query("INSERT INTO olympus.owner_preference (member_id, quiet_start, quiet_end, digest_time, updated_at) VALUES ($1, '00:00', '00:00', '23:59:59.999999', now())")
        .bind(member.as_uuid())
        .execute(&db.admin)
        .await
        .expect("insert preference fixture");
}
