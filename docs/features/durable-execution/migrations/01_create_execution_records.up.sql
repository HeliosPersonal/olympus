-- Additive schema for the server-owned run store. The runner owns transactions.
CREATE TABLE runs (
    run_id TEXT PRIMARY KEY NOT NULL,
    workspace_id TEXT NOT NULL,
    task_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    workflow_revision TEXT NOT NULL,
    config_json TEXT NOT NULL CHECK (json_valid(config_json)),
    source_sha TEXT NOT NULL,
    status TEXT NOT NULL,
    idempotency_key TEXT NOT NULL,
    actor_id TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    UNIQUE (workspace_id, idempotency_key),
    UNIQUE (run_id, project_id)
);

CREATE INDEX execution_runs_by_task ON runs (workspace_id, project_id, task_id, created_at);
CREATE INDEX execution_runs_by_queue ON runs (status, created_at);

CREATE TABLE steps (
    run_id TEXT NOT NULL REFERENCES runs (run_id) ON DELETE RESTRICT,
    step_id TEXT NOT NULL,
    status TEXT NOT NULL,
    ordinal INTEGER NOT NULL CHECK (ordinal >= 0),
    PRIMARY KEY (run_id, step_id)
);

CREATE INDEX execution_steps_by_queue ON steps (status, run_id, ordinal);

CREATE TABLE attempts (
    run_id TEXT NOT NULL,
    step_id TEXT NOT NULL,
    attempt_no INTEGER NOT NULL CHECK (attempt_no > 0),
    lease_id TEXT,
    lease_until INTEGER,
    operation_key TEXT NOT NULL UNIQUE,
    checkpoint_ref TEXT,
    usage_json TEXT CHECK (usage_json IS NULL OR json_valid(usage_json)),
    outcome TEXT,
    PRIMARY KEY (run_id, step_id, attempt_no),
    FOREIGN KEY (run_id, step_id) REFERENCES steps (run_id, step_id) ON DELETE RESTRICT,
    CHECK ((lease_id IS NULL) = (lease_until IS NULL))
);

CREATE INDEX execution_attempts_by_lease_deadline
    ON attempts (lease_until) WHERE lease_id IS NOT NULL AND outcome IS NULL;

CREATE TABLE run_events (
    run_id TEXT NOT NULL REFERENCES runs (run_id) ON DELETE RESTRICT,
    seq INTEGER NOT NULL CHECK (seq > 0),
    kind TEXT NOT NULL,
    recorded_at INTEGER NOT NULL,
    payload_json TEXT NOT NULL CHECK (json_valid(payload_json)),
    PRIMARY KEY (run_id, seq)
);

CREATE TABLE run_artifacts (
    run_id TEXT NOT NULL REFERENCES runs (run_id) ON DELETE RESTRICT,
    ref TEXT NOT NULL,
    digest TEXT NOT NULL,
    media_type TEXT NOT NULL,
    recorded_at INTEGER NOT NULL,
    PRIMARY KEY (run_id, ref)
);
