-- Apply after the staging evidence pair with foreign keys enabled.
CREATE TABLE approval_events (
    event_id TEXT PRIMARY KEY NOT NULL,
    promotion_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    actor_id TEXT NOT NULL,
    decision TEXT NOT NULL CHECK (decision IN ('approved', 'rejected')),
    staging_evidence_id TEXT NOT NULL,
    source_sha TEXT NOT NULL,
    image_digest TEXT NOT NULL,
    staging_target_revision TEXT NOT NULL,
    production_target_revision TEXT NOT NULL,
    occurred_at INTEGER NOT NULL,
    supersedes_event_id TEXT REFERENCES approval_events (event_id) ON DELETE RESTRICT,
    FOREIGN KEY (run_id, project_id) REFERENCES runs (run_id, project_id) ON DELETE RESTRICT,
    FOREIGN KEY (staging_evidence_id, run_id) REFERENCES staging_evidence (staging_evidence_id, run_id) ON DELETE RESTRICT,
    UNIQUE (event_id, promotion_id, decision, production_target_revision, image_digest)
);

CREATE INDEX production_approval_by_promotion ON approval_events (promotion_id, occurred_at);

CREATE TRIGGER production_approval_no_update
BEFORE UPDATE ON approval_events
BEGIN
    SELECT RAISE(ABORT, 'approval events are append-only');
END;

CREATE TRIGGER production_approval_no_delete
BEFORE DELETE ON approval_events
BEGIN
    SELECT RAISE(ABORT, 'approval events are append-only');
END;

CREATE TABLE production_dispatches (
    promotion_id TEXT PRIMARY KEY NOT NULL,
    operation_key TEXT NOT NULL UNIQUE,
    decision_event_id TEXT NOT NULL,
    decision TEXT NOT NULL DEFAULT 'approved' CHECK (decision = 'approved'),
    desired_commit TEXT NOT NULL,
    target_revision TEXT NOT NULL,
    requested_digest TEXT NOT NULL,
    workflow_run_id TEXT,
    outcome TEXT,
    FOREIGN KEY (decision_event_id, promotion_id, decision, target_revision, requested_digest)
        REFERENCES approval_events (event_id, promotion_id, decision, production_target_revision, image_digest) ON DELETE RESTRICT,
    UNIQUE (promotion_id, operation_key, desired_commit, target_revision, requested_digest)
);

CREATE TABLE production_claims (
    promotion_id TEXT PRIMARY KEY NOT NULL,
    operation_key TEXT NOT NULL,
    workflow_subject TEXT NOT NULL,
    desired_commit TEXT NOT NULL,
    target_revision TEXT NOT NULL,
    requested_digest TEXT NOT NULL,
    claimed_at INTEGER NOT NULL,
    FOREIGN KEY (promotion_id, operation_key, desired_commit, target_revision, requested_digest)
        REFERENCES production_dispatches (promotion_id, operation_key, desired_commit, target_revision, requested_digest) ON DELETE RESTRICT
);

CREATE TABLE production_observations (
    observation_id TEXT PRIMARY KEY NOT NULL,
    promotion_id TEXT NOT NULL REFERENCES production_dispatches (promotion_id) ON DELETE RESTRICT,
    event_id TEXT NOT NULL,
    workflow_run_id TEXT NOT NULL,
    desired_commit TEXT NOT NULL,
    observed_digest TEXT,
    started_at INTEGER NOT NULL,
    ended_at INTEGER NOT NULL CHECK (ended_at >= started_at),
    state TEXT NOT NULL,
    evidence_refs_json TEXT NOT NULL CHECK (json_valid(evidence_refs_json)),
    UNIQUE (promotion_id, event_id)
);

CREATE TABLE production_findings (
    finding_id TEXT PRIMARY KEY NOT NULL,
    run_id TEXT NOT NULL REFERENCES runs (run_id) ON DELETE RESTRICT,
    observation_id TEXT NOT NULL REFERENCES production_observations (observation_id) ON DELETE RESTRICT,
    fingerprint TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    UNIQUE (run_id, fingerprint)
);
