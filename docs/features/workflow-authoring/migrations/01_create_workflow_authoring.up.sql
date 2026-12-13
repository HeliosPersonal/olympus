-- Additive input. The migration runner owns the transaction and enables foreign keys.
CREATE TABLE workflow_authoring_workflows (
    workspace_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    workflow_id TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, project_id, workflow_id)
);

CREATE TABLE workflow_authoring_drafts (
    workspace_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    workflow_id TEXT NOT NULL,
    draft_revision INTEGER NOT NULL CHECK (draft_revision > 0),
    graph_json TEXT NOT NULL CHECK (json_valid(graph_json) AND json_type(graph_json) = 'object'),
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, project_id, workflow_id),
    FOREIGN KEY (workspace_id, project_id, workflow_id)
        REFERENCES workflow_authoring_workflows (workspace_id, project_id, workflow_id)
);

CREATE TABLE workflow_authoring_revisions (
    workspace_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    workflow_id TEXT NOT NULL,
    revision INTEGER NOT NULL CHECK (revision > 0),
    source_draft_revision INTEGER NOT NULL CHECK (source_draft_revision > 0),
    graph_json TEXT NOT NULL CHECK (json_valid(graph_json) AND json_type(graph_json) = 'object'),
    target_bindings_json TEXT NOT NULL CHECK (json_valid(target_bindings_json) AND json_type(target_bindings_json) = 'array'),
    release_eligibility TEXT NOT NULL CHECK (release_eligibility IN ('blocked', 'eligible-for-policy-verification')),
    release_block_code TEXT,
    request_key TEXT NOT NULL CHECK (length(request_key) > 0),
    request_fingerprint TEXT NOT NULL CHECK (length(request_fingerprint) > 0),
    actor_id TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    CHECK ((release_eligibility = 'blocked') = (release_block_code IS NOT NULL)),
    PRIMARY KEY (workspace_id, project_id, workflow_id, revision),
    UNIQUE (workspace_id, project_id, workflow_id, source_draft_revision),
    UNIQUE (workspace_id, project_id, workflow_id, request_key),
    FOREIGN KEY (workspace_id, project_id, workflow_id)
        REFERENCES workflow_authoring_workflows (workspace_id, project_id, workflow_id)
);

CREATE TRIGGER workflow_authoring_revisions_reject_update
BEFORE UPDATE ON workflow_authoring_revisions
BEGIN
    SELECT RAISE(ABORT, 'published workflow revisions are immutable');
END;

CREATE TRIGGER workflow_authoring_revisions_reject_delete
BEFORE DELETE ON workflow_authoring_revisions
BEGIN
    SELECT RAISE(ABORT, 'published workflow revisions are retained');
END;

CREATE TABLE workflow_authoring_activation (
    workspace_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    workflow_id TEXT NOT NULL,
    revision INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, project_id, workflow_id),
    FOREIGN KEY (workspace_id, project_id, workflow_id, revision)
        REFERENCES workflow_authoring_revisions (workspace_id, project_id, workflow_id, revision)
);

CREATE TABLE workflow_authoring_run_pins (
    workspace_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    workflow_id TEXT NOT NULL,
    revision INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, project_id, run_id),
    FOREIGN KEY (workspace_id, project_id, workflow_id, revision)
        REFERENCES workflow_authoring_revisions (workspace_id, project_id, workflow_id, revision)
);

CREATE TRIGGER workflow_authoring_run_pins_reject_update
BEFORE UPDATE ON workflow_authoring_run_pins
BEGIN
    SELECT RAISE(ABORT, 'workflow run pins are immutable');
END;

CREATE TABLE workflow_authoring_events (
    event_id TEXT PRIMARY KEY NOT NULL,
    workspace_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    workflow_id TEXT NOT NULL,
    subject_revision INTEGER NOT NULL CHECK (subject_revision > 0),
    kind TEXT NOT NULL CHECK (kind IN ('workflow.draft-updated', 'workflow.revision-published', 'workflow.publication-blocked')),
    actor_id TEXT NOT NULL,
    reason_code TEXT,
    recorded_at INTEGER NOT NULL,
    FOREIGN KEY (workspace_id, project_id, workflow_id)
        REFERENCES workflow_authoring_workflows (workspace_id, project_id, workflow_id)
);

CREATE INDEX workflow_authoring_events_by_workflow
    ON workflow_authoring_events (workspace_id, project_id, workflow_id, recorded_at);
