CREATE TABLE olympus.artifact (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    run_id uuid NOT NULL,
    step_id uuid,
    attempt_id uuid,
    name text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 255 AND strpos(name, '/') = 0 AND strpos(name, chr(92)) = 0 AND name NOT IN ('.', '..')),
    media_type text NOT NULL CHECK (media_type ~ '^[a-z0-9.+-]+/[a-z0-9.+-]+$'),
    size_bytes bigint NOT NULL CHECK (size_bytes >= 0),
    sha256 bytea NOT NULL CHECK (octet_length(sha256) = 32),
    storage_key text NOT NULL UNIQUE,
    created_by text NOT NULL,
    created_at timestamptz NOT NULL,
    FOREIGN KEY (run_id, project_id) REFERENCES olympus.run(id, project_id),
    FOREIGN KEY (step_id, project_id) REFERENCES olympus.step(id, project_id),
    FOREIGN KEY (attempt_id, project_id) REFERENCES olympus.attempt(id, project_id),
    UNIQUE (id, project_id)
);
CREATE INDEX artifact_run_id_idx ON olympus.artifact (run_id, created_at);
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.artifact FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
GRANT SELECT, INSERT ON olympus.artifact TO olympus_app;
ALTER TABLE olympus.step_receipt_artifact ADD FOREIGN KEY (artifact_id) REFERENCES olympus.artifact(id);
