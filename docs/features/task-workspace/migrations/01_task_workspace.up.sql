CREATE TABLE task_workspace_tasks (
    project_id TEXT NOT NULL,
    task_id TEXT NOT NULL,
    current_revision INTEGER NOT NULL CHECK (current_revision > 0),
    queue_state TEXT NOT NULL CHECK (queue_state IN ('draft', 'backlog')),
    origin TEXT NOT NULL CHECK (origin IN ('live', 'rehearsal')),
    archive_ref TEXT,
    PRIMARY KEY (project_id, task_id),
    CHECK ((origin = 'live' AND archive_ref IS NULL) OR (origin = 'rehearsal' AND archive_ref IS NOT NULL))
);

CREATE TABLE task_workspace_revisions (
    project_id TEXT NOT NULL,
    task_id TEXT NOT NULL,
    revision INTEGER NOT NULL CHECK (revision > 0),
    intake_mode TEXT NOT NULL CHECK (intake_mode IN ('quick', 'structured', 'defect')),
    validated_payload_json TEXT NOT NULL CHECK (json_valid(validated_payload_json)),
    actor_ref TEXT NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (project_id, task_id, revision),
    FOREIGN KEY (project_id, task_id) REFERENCES task_workspace_tasks (project_id, task_id)
);

CREATE TABLE task_workspace_receipts (
    project_id TEXT NOT NULL,
    actor_ref TEXT NOT NULL,
    operation TEXT NOT NULL,
    request_key_hash TEXT NOT NULL,
    payload_sha TEXT NOT NULL,
    task_id TEXT NOT NULL,
    task_revision INTEGER NOT NULL CHECK (task_revision > 0),
    PRIMARY KEY (project_id, actor_ref, operation, request_key_hash),
    FOREIGN KEY (project_id, task_id, task_revision) REFERENCES task_workspace_revisions (project_id, task_id, revision)
);

CREATE TABLE task_workspace_events (
    event_id TEXT PRIMARY KEY NOT NULL,
    project_id TEXT NOT NULL,
    task_id TEXT NOT NULL,
    revision INTEGER NOT NULL CHECK (revision > 0),
    actor_ref TEXT NOT NULL,
    actor_type TEXT NOT NULL,
    type TEXT NOT NULL,
    scoped_ref TEXT,
    occurred_at TEXT NOT NULL,
    FOREIGN KEY (project_id, task_id, revision) REFERENCES task_workspace_revisions (project_id, task_id, revision)
);

CREATE TABLE task_workspace_evidence_links (
    link_id TEXT PRIMARY KEY NOT NULL,
    project_id TEXT NOT NULL,
    task_id TEXT NOT NULL,
    run_id TEXT,
    authority_type TEXT NOT NULL,
    authority_ref TEXT NOT NULL,
    evidence_revision INTEGER NOT NULL CHECK (evidence_revision > 0),
    FOREIGN KEY (project_id, task_id) REFERENCES task_workspace_tasks (project_id, task_id)
);

CREATE INDEX task_workspace_by_project_queue ON task_workspace_tasks (project_id, queue_state, task_id);
CREATE INDEX task_workspace_links_by_task ON task_workspace_evidence_links (project_id, task_id, run_id);
