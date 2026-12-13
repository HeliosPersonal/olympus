CREATE TABLE workspace_identities (
    id TEXT PRIMARY KEY NOT NULL,
    issuer TEXT NOT NULL,
    subject TEXT NOT NULL,
    display_name TEXT NOT NULL,
    UNIQUE (issuer, subject)
);

CREATE TABLE workspace_memberships (
    id TEXT PRIMARY KEY NOT NULL,
    workspace_id TEXT NOT NULL,
    identity_id TEXT NOT NULL REFERENCES workspace_identities(id),
    role TEXT NOT NULL CHECK (role IN ('owner', 'observer')),
    state TEXT NOT NULL CHECK (state IN ('active', 'revoked')),
    revision INTEGER NOT NULL CHECK (revision > 0),
    revoked_at TEXT,
    UNIQUE (workspace_id, identity_id),
    CHECK ((state = 'active' AND revoked_at IS NULL) OR (state = 'revoked' AND revoked_at IS NOT NULL))
);

CREATE UNIQUE INDEX workspace_single_owner ON workspace_memberships (workspace_id) WHERE role = 'owner';

CREATE TABLE workspace_auth_requests (
    state_hash TEXT PRIMARY KEY NOT NULL,
    nonce_hash TEXT NOT NULL,
    protected_verifier TEXT NOT NULL,
    return_path TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    consumed_at TEXT
);

CREATE TABLE workspace_sessions (
    session_hash TEXT PRIMARY KEY NOT NULL,
    public_ref TEXT UNIQUE NOT NULL,
    membership_id TEXT NOT NULL REFERENCES workspace_memberships(id),
    membership_revision INTEGER NOT NULL CHECK (membership_revision > 0),
    issued_at TEXT NOT NULL,
    last_seen_at TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    revoked_at TEXT,
    device_label TEXT
);

CREATE INDEX workspace_sessions_by_membership ON workspace_sessions (membership_id, revoked_at);

CREATE TABLE workspace_security_events (
    event_id TEXT PRIMARY KEY NOT NULL,
    workspace_id TEXT,
    actor_id TEXT,
    project_id TEXT,
    subject_ref TEXT,
    action TEXT NOT NULL,
    outcome TEXT NOT NULL,
    reason_code TEXT,
    correlation_id TEXT NOT NULL,
    occurred_at TEXT NOT NULL
);

CREATE TABLE workspace_membership_receipts (
    workspace_id TEXT NOT NULL,
    actor_id TEXT NOT NULL,
    operation TEXT NOT NULL,
    request_key_hash TEXT NOT NULL,
    payload_hash TEXT NOT NULL,
    membership_id TEXT NOT NULL REFERENCES workspace_memberships(id),
    outcome_revision INTEGER NOT NULL CHECK (outcome_revision > 0),
    PRIMARY KEY (workspace_id, actor_id, operation, request_key_hash)
);
