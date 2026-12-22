//! Adapter tests for the identity port, against a disposable PostgreSQL through olympus-testkit.
//! The fixtures are inserted as the fixture administrator; the adapter runs as the application role.

use chrono::{DateTime, Duration, TimeZone, Utc};
use olympus_app::identity::{ClaimOwner, IdentityStore, NewLoginAttempt};
use olympus_postgres::PgIdentity;
use olympus_testkit::TestDb;
use uuid::Uuid;

const ISSUER: &str = "https://issuer.example";

fn fixed_now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 6, 1, 12, 0, 0)
        .single()
        .expect("fixed test instant")
}

fn token(seed: u8) -> Vec<u8> {
    vec![seed; 32]
}

fn identity(db: &TestDb) -> PgIdentity {
    PgIdentity::new(db.app.clone())
}

async fn insert_member(db: &TestDb, subject: &str, role: &str, status: &str) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO olympus.member (id, issuer, subject, display_name, role, status) \
         VALUES ($1, $2, $3, 'Member', $4::olympus.member_role, $5::olympus.member_status)",
    )
    .bind(id)
    .bind(ISSUER)
    .bind(subject)
    .bind(role)
    .bind(status)
    .execute(&db.admin)
    .await
    .expect("member fixture");
    id
}

/// Inserts a session row. A linked session has `member`; a pending one has `pending_subject`.
async fn insert_session(
    db: &TestDb,
    hash: &[u8],
    member: Option<Uuid>,
    pending_subject: Option<&str>,
    expires_at: DateTime<Utc>,
    revoked_at: Option<DateTime<Utc>>,
) {
    sqlx::query(
        "INSERT INTO olympus.session \
         (id, token_hash, member_id, pending_issuer, pending_subject, csrf_token, auth_time, expires_at, revoked_at) \
         VALUES ($1, $2, $3, $4, $5, 'csrf-fixture', $6, $7, $8)",
    )
    .bind(Uuid::now_v7())
    .bind(hash)
    .bind(member)
    .bind(pending_subject.map(|_| ISSUER))
    .bind(pending_subject)
    .bind(fixed_now())
    .bind(expires_at)
    .bind(revoked_at)
    .execute(&db.admin)
    .await
    .expect("session fixture");
}

#[tokio::test]
async fn session_reports_inactive_member() {
    let db = TestDb::fresh().await;
    let now = fixed_now();
    let revoked = insert_member(&db, "revoked-subject", "observer", "revoked").await;
    let active = insert_member(&db, "active-subject", "observer", "active").await;
    insert_session(
        &db,
        &token(1),
        Some(revoked),
        None,
        now + Duration::hours(1),
        None,
    )
    .await;
    insert_session(
        &db,
        &token(2),
        Some(active),
        None,
        now + Duration::hours(1),
        None,
    )
    .await;

    let inactive = identity(&db)
        .session(&token(1), now)
        .await
        .expect("session lookup")
        .expect("an unrevoked, unexpired session of a revoked member is still returned")
        .member
        .expect("the session is linked to a member");
    assert_eq!(inactive.id.as_uuid(), revoked);
    assert!(!inactive.active, "a revoked member must read as inactive");

    let live = identity(&db)
        .session(&token(2), now)
        .await
        .expect("session lookup")
        .expect("an active member's session is returned")
        .member
        .expect("the session is linked to a member");
    assert_eq!(live.id.as_uuid(), active);
    assert!(live.active, "an active member must read as active");
}

#[tokio::test]
async fn session_hides_expired_and_revoked() {
    let db = TestDb::fresh().await;
    let now = fixed_now();
    let member = insert_member(&db, "owner-subject", "observer", "active").await;
    insert_session(
        &db,
        &token(3),
        Some(member),
        None,
        now + Duration::hours(1),
        None,
    )
    .await;
    insert_session(
        &db,
        &token(4),
        Some(member),
        None,
        now - Duration::seconds(1),
        None,
    )
    .await;
    insert_session(
        &db,
        &token(5),
        Some(member),
        None,
        now + Duration::hours(1),
        Some(now - Duration::minutes(1)),
    )
    .await;

    let store = identity(&db);
    assert!(
        store
            .session(&token(3), now)
            .await
            .expect("session lookup")
            .is_some(),
        "control: a live session is returned"
    );
    assert!(
        store
            .session(&token(4), now)
            .await
            .expect("session lookup")
            .is_none(),
        "an expired session is not returned"
    );
    assert!(
        store
            .session(&token(5), now)
            .await
            .expect("session lookup")
            .is_none(),
        "a revoked session is not returned"
    );
}

#[tokio::test]
async fn claim_owner_is_atomic_and_unique() {
    let db = TestDb::fresh().await;
    let now = fixed_now();
    insert_session(
        &db,
        &token(10),
        None,
        Some("owner-a"),
        now + Duration::hours(1),
        None,
    )
    .await;
    insert_session(
        &db,
        &token(11),
        None,
        Some("owner-b"),
        now + Duration::hours(1),
        None,
    )
    .await;
    let store = identity(&db);

    let ClaimOwner::Claimed(owner) = store
        .claim_owner(&token(10), now)
        .await
        .expect("first claim is a valid operation")
    else {
        panic!("the first pending session must claim the owner role");
    };

    let role: String = sqlx::query_scalar(
        "SELECT role::text FROM olympus.member WHERE id = $1 AND status = 'active'",
    )
    .bind(owner.as_uuid())
    .fetch_one(&db.admin)
    .await
    .expect("claimed owner row");
    assert_eq!(role, "owner");

    let linked: Option<Uuid> =
        sqlx::query_scalar("SELECT member_id FROM olympus.session WHERE token_hash = $1")
            .bind(token(10))
            .fetch_one(&db.admin)
            .await
            .expect("claimed session row");
    assert_eq!(
        linked,
        Some(owner.as_uuid()),
        "the pending session is linked to the owner"
    );

    let audited: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM olympus.audit_event \
         WHERE event_name = 'auth.owner.claimed' AND payload->>'member_id' = $1",
    )
    .bind(owner.as_uuid().to_string())
    .fetch_one(&db.admin)
    .await
    .expect("audit count");
    assert_eq!(audited, 1, "the claim writes exactly one audit event");

    let second = store
        .claim_owner(&token(11), now)
        .await
        .expect("second claim is a valid operation");
    assert!(
        matches!(second, ClaimOwner::AlreadyClaimed),
        "a second pending session must not claim the owner role again"
    );

    let owners: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM olympus.member WHERE role = 'owner' AND status = 'active'",
    )
    .fetch_one(&db.admin)
    .await
    .expect("owner count");
    assert_eq!(owners, 1, "exactly one active owner exists");
    let audits: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM olympus.audit_event WHERE event_name = 'auth.owner.claimed'",
    )
    .fetch_one(&db.admin)
    .await
    .expect("audit count");
    assert_eq!(audits, 1, "the refused claim writes no audit event");
}

#[tokio::test]
async fn login_attempt_is_consumed_once() {
    let db = TestDb::fresh().await;
    let now = fixed_now();
    let store = identity(&db);
    store
        .begin_login(NewLoginAttempt {
            state: "state-1".to_owned(),
            nonce: "nonce-1".to_owned(),
            code_verifier: "verifier-1".to_owned(),
            return_to: "/projects".to_owned(),
            reauth: false,
            created_at: now,
            expires_at: now + Duration::minutes(10),
        })
        .await
        .expect("login attempt is stored");

    let first = store
        .consume_login("state-1", now)
        .await
        .expect("first consume is a valid operation")
        .expect("a stored, unexpired login attempt is consumed");
    assert_eq!(first.nonce, "nonce-1");
    assert_eq!(first.code_verifier, "verifier-1");
    assert_eq!(first.return_to, "/projects");

    let second = store
        .consume_login("state-1", now)
        .await
        .expect("second consume is a valid operation");
    assert!(
        second.is_none(),
        "a login attempt can be consumed only once"
    );
}

#[tokio::test]
async fn claim_owner_refuses_unusable_sessions() {
    let now = fixed_now();

    // A revoked pending session cannot claim the owner role.
    let db = TestDb::fresh().await;
    insert_session(
        &db,
        &token(20),
        None,
        Some("owner-revoked"),
        now + Duration::hours(1),
        Some(now - Duration::minutes(1)),
    )
    .await;
    assert_claim_refused(&db, &token(20), now, "a revoked pending session").await;

    // An expired pending session cannot claim the owner role.
    let db = TestDb::fresh().await;
    insert_session(
        &db,
        &token(21),
        None,
        Some("owner-expired"),
        now - Duration::seconds(1),
        None,
    )
    .await;
    assert_claim_refused(&db, &token(21), now, "an expired pending session").await;

    // A session already linked to a member cannot claim the owner role again.
    let db = TestDb::fresh().await;
    let observer = insert_member(&db, "observer-subject", "observer", "active").await;
    insert_session(
        &db,
        &token(22),
        Some(observer),
        None,
        now + Duration::hours(1),
        None,
    )
    .await;
    assert_claim_refused(&db, &token(22), now, "an already linked session").await;
}

async fn assert_claim_refused(db: &TestDb, hash: &[u8], now: DateTime<Utc>, case: &str) {
    let members_before: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.member")
        .fetch_one(&db.admin)
        .await
        .expect("member count before");

    let result = identity(db)
        .claim_owner(hash, now)
        .await
        .expect("a refused claim is a valid operation");
    assert_eq!(
        result,
        ClaimOwner::NoPendingSession,
        "{case} must not claim the owner role"
    );

    let members_after: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.member")
        .fetch_one(&db.admin)
        .await
        .expect("member count after");
    assert_eq!(
        members_after, members_before,
        "{case} must not create a member"
    );

    let audits: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM olympus.audit_event WHERE event_name = 'auth.owner.claimed'",
    )
    .fetch_one(&db.admin)
    .await
    .expect("audit count");
    assert_eq!(
        audits, 0,
        "{case} must not write an owner claim audit event"
    );
}
