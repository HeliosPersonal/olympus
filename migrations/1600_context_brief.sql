CREATE TABLE olympus.context_pack (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    run_id uuid NOT NULL,
    revision int NOT NULL CHECK (revision >= 1),
    source_revision text NOT NULL CHECK (source_revision ~ '^[0-9a-f]{40}$'),
    artifact_id uuid NOT NULL,
    content_sha256 bytea NOT NULL CHECK (octet_length(content_sha256) = 32),
    explorer_attempt_id uuid,
    summary jsonb NOT NULL,
    created_by text NOT NULL,
    created_at timestamptz NOT NULL,
    FOREIGN KEY (run_id, project_id) REFERENCES olympus.run(id, project_id),
    FOREIGN KEY (artifact_id, project_id) REFERENCES olympus.artifact(id, project_id),
    FOREIGN KEY (explorer_attempt_id, project_id) REFERENCES olympus.attempt(id, project_id),
    UNIQUE (run_id, revision),
    UNIQUE (id, project_id)
);
CREATE TABLE olympus.analyst_brief (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    run_id uuid NOT NULL,
    task_id uuid NOT NULL,
    task_revision int NOT NULL,
    revision int NOT NULL CHECK (revision >= 1),
    supersedes_id uuid,
    context_pack_id uuid NOT NULL,
    artifact_id uuid NOT NULL,
    content_sha256 bytea NOT NULL CHECK (octet_length(content_sha256) = 32),
    criteria_count int NOT NULL,
    case_count int NOT NULL,
    analyst_attempt_id uuid,
    reason text NOT NULL CHECK (char_length(reason) BETWEEN 1 AND 500),
    created_by text NOT NULL,
    created_at timestamptz NOT NULL,
    FOREIGN KEY (run_id, project_id) REFERENCES olympus.run(id, project_id),
    FOREIGN KEY (task_id, project_id) REFERENCES olympus.task(id, project_id),
    FOREIGN KEY (supersedes_id, project_id) REFERENCES olympus.analyst_brief(id, project_id),
    FOREIGN KEY (context_pack_id, project_id) REFERENCES olympus.context_pack(id, project_id),
    FOREIGN KEY (artifact_id, project_id) REFERENCES olympus.artifact(id, project_id),
    FOREIGN KEY (analyst_attempt_id, project_id) REFERENCES olympus.attempt(id, project_id),
    UNIQUE (run_id, revision),
    UNIQUE (id, project_id),
    CHECK ((revision = 1) = (supersedes_id IS NULL))
);
CREATE TABLE olympus.attempt_input_pin (
    attempt_id uuid PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    run_id uuid NOT NULL,
    role text NOT NULL CHECK (role IN ('developer', 'qa', 'oracle')),
    brief_id uuid NOT NULL,
    context_pack_id uuid NOT NULL,
    source_revision text NOT NULL CHECK (source_revision ~ '^[0-9a-f]{40}$'),
    pinned_at timestamptz NOT NULL,
    FOREIGN KEY (attempt_id, project_id) REFERENCES olympus.attempt(id, project_id),
    FOREIGN KEY (run_id, project_id) REFERENCES olympus.run(id, project_id),
    FOREIGN KEY (brief_id, project_id) REFERENCES olympus.analyst_brief(id, project_id),
    FOREIGN KEY (context_pack_id, project_id) REFERENCES olympus.context_pack(id, project_id)
);
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.context_pack FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.analyst_brief FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.attempt_input_pin FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
GRANT SELECT, INSERT ON olympus.context_pack, olympus.analyst_brief, olympus.attempt_input_pin TO olympus_app;
