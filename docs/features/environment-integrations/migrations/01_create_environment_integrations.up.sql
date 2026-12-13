-- Additive input. The migration runner owns the transaction and enables foreign keys.
CREATE TABLE environment_admin_environments (
    workspace_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    environment_id TEXT NOT NULL,
    label TEXT NOT NULL CHECK (length(label) > 0),
    lifecycle TEXT NOT NULL CHECK (lifecycle IN ('active', 'retired', 'unverified')),
    PRIMARY KEY (workspace_id, project_id, environment_id)
);

CREATE TABLE environment_admin_target_revisions (
    workspace_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    environment_id TEXT NOT NULL,
    revision INTEGER NOT NULL CHECK (revision > 0),
    cluster_id TEXT NOT NULL,
    namespace TEXT NOT NULL CHECK (length(namespace) > 0),
    workload_reference_id TEXT,
    ingress_reference_id TEXT,
    secret_reference_id TEXT,
    protection_class TEXT NOT NULL CHECK (protection_class IN ('unknown', 'nonproduction', 'production')),
    policy_revision TEXT NOT NULL,
    evidence_ref TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, project_id, environment_id, revision),
    FOREIGN KEY (workspace_id, project_id, environment_id)
        REFERENCES environment_admin_environments (workspace_id, project_id, environment_id)
);

CREATE TRIGGER environment_admin_target_revisions_reject_update
BEFORE UPDATE ON environment_admin_target_revisions
BEGIN
    SELECT RAISE(ABORT, 'target binding revisions are immutable');
END;

CREATE TRIGGER environment_admin_target_revisions_reject_delete
BEFORE DELETE ON environment_admin_target_revisions
BEGIN
    SELECT RAISE(ABORT, 'target binding revisions are retained');
END;

CREATE TABLE environment_admin_active_bindings (
    workspace_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    environment_id TEXT NOT NULL,
    revision INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, project_id, environment_id),
    FOREIGN KEY (workspace_id, project_id, environment_id, revision)
        REFERENCES environment_admin_target_revisions (workspace_id, project_id, environment_id, revision)
);

CREATE TABLE environment_admin_connections (
    workspace_id TEXT NOT NULL,
    connection_id TEXT NOT NULL,
    revision INTEGER NOT NULL CHECK (revision > 0),
    provider TEXT NOT NULL CHECK (provider IN ('github', 'kubernetes', 'infisical', 'azure')),
    instance_ref TEXT NOT NULL,
    credential_ref TEXT NOT NULL,
    grant_policy_revision TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, connection_id, revision),
    UNIQUE (workspace_id, connection_id, revision, provider)
);

CREATE TRIGGER environment_admin_connections_reject_update
BEFORE UPDATE ON environment_admin_connections
BEGIN
    SELECT RAISE(ABORT, 'integration connection revisions are immutable');
END;

CREATE TABLE environment_admin_target_connections (
    workspace_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    environment_id TEXT NOT NULL,
    target_revision INTEGER NOT NULL,
    connection_id TEXT NOT NULL,
    connection_revision INTEGER NOT NULL,
    provider TEXT NOT NULL,
    PRIMARY KEY (workspace_id, project_id, environment_id, target_revision, provider, connection_id),
    UNIQUE (workspace_id, project_id, environment_id, target_revision, connection_id, connection_revision, provider),
    FOREIGN KEY (workspace_id, project_id, environment_id, target_revision)
        REFERENCES environment_admin_target_revisions (workspace_id, project_id, environment_id, revision),
    FOREIGN KEY (workspace_id, connection_id, connection_revision, provider)
        REFERENCES environment_admin_connections (workspace_id, connection_id, revision, provider)
);

CREATE TABLE environment_admin_proposals (
    workspace_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    proposal_id TEXT NOT NULL,
    environment_id TEXT NOT NULL,
    proposer_id TEXT NOT NULL,
    expected_revision INTEGER NOT NULL CHECK (expected_revision >= 0),
    connection_id TEXT NOT NULL,
    connection_revision INTEGER NOT NULL,
    target_reference_id TEXT NOT NULL,
    fingerprint TEXT NOT NULL CHECK (length(fingerprint) > 0),
    protection_class TEXT NOT NULL CHECK (protection_class IN ('unknown', 'nonproduction', 'production')),
    phase TEXT NOT NULL CHECK (phase IN ('ready', 'blocked', 'confirmed')),
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL CHECK (expires_at > created_at),
    PRIMARY KEY (workspace_id, project_id, proposal_id),
    FOREIGN KEY (workspace_id, connection_id, connection_revision)
        REFERENCES environment_admin_connections (workspace_id, connection_id, revision)
);

CREATE TABLE environment_admin_binding_requests (
    workspace_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    environment_id TEXT NOT NULL,
    resulting_revision INTEGER NOT NULL,
    request_key TEXT NOT NULL CHECK (length(request_key) > 0),
    request_fingerprint TEXT NOT NULL CHECK (length(request_fingerprint) > 0),
    action TEXT NOT NULL CHECK (action IN ('confirm', 'retire')),
    PRIMARY KEY (workspace_id, project_id, request_key),
    FOREIGN KEY (workspace_id, project_id, environment_id, resulting_revision)
        REFERENCES environment_admin_target_revisions (workspace_id, project_id, environment_id, revision)
);

CREATE TABLE environment_admin_grants (
    workspace_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    environment_id TEXT NOT NULL,
    target_revision INTEGER NOT NULL,
    grant_id TEXT NOT NULL,
    connection_id TEXT NOT NULL,
    connection_revision INTEGER NOT NULL,
    provider TEXT NOT NULL,
    operation TEXT NOT NULL,
    scope_reference_id TEXT NOT NULL,
    subject_kind TEXT NOT NULL CHECK (subject_kind IN ('owner', 'workload', 'agent')),
    subject_id TEXT NOT NULL,
    task_id TEXT,
    run_id TEXT,
    attempt_id TEXT,
    policy_revision TEXT NOT NULL,
    issued_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL CHECK (expires_at > issued_at),
    revoked_at INTEGER CHECK (revoked_at IS NULL OR revoked_at >= issued_at),
    CHECK (
        (subject_kind = 'agent' AND task_id IS NOT NULL AND run_id IS NOT NULL AND attempt_id IS NOT NULL)
        OR (subject_kind IN ('owner', 'workload') AND task_id IS NULL AND run_id IS NULL AND attempt_id IS NULL)
    ),
    PRIMARY KEY (workspace_id, project_id, grant_id),
    UNIQUE (workspace_id, project_id, environment_id, target_revision, grant_id, connection_id, connection_revision, provider, operation),
    FOREIGN KEY (workspace_id, project_id, environment_id, target_revision, connection_id, connection_revision, provider)
        REFERENCES environment_admin_target_connections (workspace_id, project_id, environment_id, target_revision, connection_id, connection_revision, provider)
);

CREATE TABLE environment_admin_probes (
    workspace_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    environment_id TEXT NOT NULL,
    target_revision INTEGER NOT NULL,
    probe_id TEXT NOT NULL,
    connection_id TEXT NOT NULL,
    connection_revision INTEGER NOT NULL,
    provider TEXT NOT NULL,
    capability TEXT NOT NULL,
    outcome TEXT NOT NULL CHECK (outcome IN ('verified', 'restricted', 'expired', 'unavailable', 'unknown')),
    checked_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL CHECK (expires_at > checked_at),
    evidence_ref TEXT,
    PRIMARY KEY (workspace_id, project_id, probe_id),
    FOREIGN KEY (workspace_id, project_id, environment_id, target_revision, connection_id, connection_revision, provider)
        REFERENCES environment_admin_target_connections (workspace_id, project_id, environment_id, target_revision, connection_id, connection_revision, provider)
);

CREATE TABLE environment_admin_operations (
    workspace_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    environment_id TEXT NOT NULL,
    target_revision INTEGER NOT NULL,
    operation_id TEXT NOT NULL,
    grant_id TEXT NOT NULL,
    connection_id TEXT NOT NULL,
    connection_revision INTEGER NOT NULL,
    provider TEXT NOT NULL,
    action TEXT NOT NULL,
    resource_reference_id TEXT NOT NULL,
    request_key TEXT NOT NULL CHECK (length(request_key) > 0),
    -- Only a fingerprint of canonical non-secret request metadata. No value-bearing handles.
    request_fingerprint TEXT NOT NULL CHECK (length(request_fingerprint) > 0),
    expected_resource_version TEXT,
    phase TEXT NOT NULL CHECK (phase IN ('requested', 'blocked', 'reconciling', 'failed', 'settled')),
    actor_id TEXT NOT NULL,
    evidence_ref TEXT,
    created_at INTEGER NOT NULL,
    CHECK (
        (provider = 'kubernetes' AND action IN ('workload-status', 'sanitized-logs'))
        OR (provider = 'infisical' AND action IN ('create-secret', 'read-secret', 'update-secret', 'delete-secret'))
    ),
    CHECK (action NOT IN ('read-secret', 'update-secret', 'delete-secret') OR expected_resource_version IS NOT NULL),
    PRIMARY KEY (workspace_id, project_id, operation_id),
    UNIQUE (workspace_id, project_id, request_key),
    FOREIGN KEY (workspace_id, project_id, environment_id, target_revision, grant_id, connection_id, connection_revision, provider, action)
        REFERENCES environment_admin_grants (workspace_id, project_id, environment_id, target_revision, grant_id, connection_id, connection_revision, provider, operation)
);

CREATE TABLE environment_admin_starter_steps (
    workspace_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    plan_id TEXT NOT NULL,
    plan_revision TEXT NOT NULL,
    step_key TEXT NOT NULL,
    connection_id TEXT NOT NULL,
    connection_revision INTEGER NOT NULL,
    provider TEXT NOT NULL CHECK (provider = 'infisical'),
    grant_reference_id TEXT NOT NULL,
    environment_locator_id TEXT NOT NULL,
    secret_reference_locator_id TEXT NOT NULL,
    phase TEXT NOT NULL CHECK (phase IN ('requested', 'blocked', 'reconciling', 'failed', 'settled')),
    evidence_ref TEXT,
    PRIMARY KEY (workspace_id, project_id, plan_id, plan_revision, step_key),
    FOREIGN KEY (workspace_id, connection_id, connection_revision, provider)
        REFERENCES environment_admin_connections (workspace_id, connection_id, revision, provider)
);

CREATE TABLE environment_admin_equivalent_evidence (
    workspace_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    environment_id TEXT NOT NULL,
    target_revision INTEGER NOT NULL,
    evidence_id TEXT NOT NULL,
    evidence_revision INTEGER NOT NULL CHECK (evidence_revision > 0),
    policy_revision TEXT NOT NULL,
    profile_revision TEXT NOT NULL,
    producer_workflow_run_id TEXT NOT NULL,
    source_sha TEXT NOT NULL,
    image_digest TEXT NOT NULL,
    evidence_ref TEXT NOT NULL,
    issued_at INTEGER NOT NULL,
    valid_until INTEGER NOT NULL CHECK (valid_until > issued_at),
    PRIMARY KEY (workspace_id, project_id, environment_id, target_revision, evidence_id, evidence_revision),
    FOREIGN KEY (workspace_id, project_id, environment_id, target_revision)
        REFERENCES environment_admin_target_revisions (workspace_id, project_id, environment_id, revision)
);

CREATE TRIGGER environment_admin_equivalent_evidence_reject_update
BEFORE UPDATE ON environment_admin_equivalent_evidence
BEGIN
    SELECT RAISE(ABORT, 'equivalent evidence revisions are immutable');
END;

CREATE TABLE environment_admin_events (
    event_id TEXT PRIMARY KEY NOT NULL,
    workspace_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    subject_id TEXT NOT NULL,
    subject_revision INTEGER NOT NULL CHECK (subject_revision > 0),
    actor_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN (
        'environment.binding-revised', 'environment.binding-retired',
        'integration.probe-recorded', 'integration.operation-settled'
    )),
    reason_code TEXT,
    recorded_at INTEGER NOT NULL
);

CREATE INDEX environment_admin_events_by_project
    ON environment_admin_events (workspace_id, project_id, recorded_at);
