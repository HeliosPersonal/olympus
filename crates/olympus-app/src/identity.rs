//! Port of login, sessions and the owner claim.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_domain::{
    domain::member::MemberRole,
    ids::{MemberId, ProjectId},
};
use uuid::Uuid;

/// An unrevoked, unexpired session.
#[derive(Debug, Clone)]
pub struct SessionRecord {
    pub id: Uuid,
    pub csrf_token: String,
    pub auth_time: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub pending_issuer: Option<String>,
    pub pending_subject: Option<String>,
    /// `None` until the session is linked to a member.
    pub member: Option<SessionMember>,
}

/// The member of a session. A caller that needs a member treats an inactive one as no session.
#[derive(Debug, Clone)]
pub struct SessionMember {
    pub id: MemberId,
    pub display_name: String,
    pub role: MemberRole,
    pub active: bool,
}

/// The member registered for an OIDC subject.
#[derive(Debug, Clone, Copy)]
pub struct KnownMember {
    pub id: MemberId,
    pub active: bool,
}

/// A consumed login attempt.
#[derive(Debug, Clone)]
pub struct LoginAttempt {
    pub nonce: String,
    pub code_verifier: String,
    pub return_to: String,
}

/// A login attempt to store.
#[derive(Debug, Clone)]
pub struct NewLoginAttempt {
    pub state: String,
    pub nonce: String,
    pub code_verifier: String,
    pub return_to: String,
    pub reauth: bool,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

/// A session to store. The adapter generates its id.
#[derive(Debug, Clone)]
pub struct NewSession {
    pub token_hash: Vec<u8>,
    pub member_id: Option<MemberId>,
    pub pending_issuer: Option<String>,
    pub pending_subject: Option<String>,
    pub csrf_token: String,
    pub auth_time: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

/// Result of claiming the owner role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimOwner {
    Claimed(MemberId),
    NoPendingSession,
    AlreadyClaimed,
}

/// Failure of the identity port. The message is the adapter error's own.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct IdentityError(Box<dyn std::error::Error + Send + Sync>);

impl IdentityError {
    pub fn new<E: std::error::Error + Send + Sync + 'static>(source: E) -> Self {
        Self(Box::new(source))
    }
}

/// Storage of members' sessions and logins.
#[async_trait]
pub trait IdentityStore: Send + Sync {
    async fn session(
        &self,
        token_hash: &[u8],
        now: DateTime<Utc>,
    ) -> Result<Option<SessionRecord>, IdentityError>;
    async fn project_grants(&self, member: MemberId) -> Result<Vec<ProjectId>, IdentityError>;
    async fn member_by_subject(
        &self,
        issuer: &str,
        subject: &str,
    ) -> Result<Option<KnownMember>, IdentityError>;
    async fn begin_login(&self, attempt: NewLoginAttempt) -> Result<(), IdentityError>;
    /// Returns the attempt only the first time, and only before it expires.
    async fn consume_login(
        &self,
        state: &str,
        now: DateTime<Utc>,
    ) -> Result<Option<LoginAttempt>, IdentityError>;
    async fn record_login_rejected(
        &self,
        reason: &str,
        now: DateTime<Utc>,
    ) -> Result<(), IdentityError>;
    /// Stores the session and its audit event in one transaction.
    async fn create_session(&self, session: NewSession) -> Result<(), IdentityError>;
    /// Revokes the session and audits it in one transaction. `false` when no live session matched.
    async fn revoke_session(
        &self,
        token_hash: &[u8],
        now: DateTime<Utc>,
    ) -> Result<bool, IdentityError>;
    /// Creates the owner from a pending session, links it and audits it in one transaction.
    async fn claim_owner(
        &self,
        token_hash: &[u8],
        now: DateTime<Utc>,
    ) -> Result<ClaimOwner, IdentityError>;
}
