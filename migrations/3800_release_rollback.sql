-- The owner's compatibility statement and the one rollback run prepared for a finding.
CREATE TABLE olympus.release_rollback_statement (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL,
    target_id uuid NOT NULL,
    from_digest text NOT NULL CHECK (from_digest ~ '^sha256:[0-9a-f]{64}$'),
    to_digest text NOT NULL CHECK (to_digest ~ '^sha256:[0-9a-f]{64}$'),
    to_source_sha text NOT NULL CHECK (to_source_sha ~ '^[0-9a-f]{40}$'),
    migrations_added int NOT NULL CHECK (migrations_added >= 0),
    infisical_compatible boolean NOT NULL,
    evidence text NOT NULL CHECK (char_length(evidence) BETWEEN 1 AND 500),
    recorded_by text NOT NULL,
    recorded_at timestamptz NOT NULL,
    CHECK (from_digest <> to_digest),
    FOREIGN KEY (target_id, project_id) REFERENCES olympus.release_target(id, project_id),
    UNIQUE (project_id, target_id, from_digest, to_digest),
    UNIQUE (id, project_id)
);

CREATE TABLE olympus.release_rollback (
    observation_id uuid PRIMARY KEY,
    project_id uuid NOT NULL,
    target_id uuid NOT NULL,
    statement_id uuid NOT NULL,
    run_id uuid NOT NULL UNIQUE,
    created_at timestamptz NOT NULL,
    FOREIGN KEY (observation_id, project_id) REFERENCES olympus.release_observation(id, project_id),
    FOREIGN KEY (target_id, project_id) REFERENCES olympus.release_target(id, project_id),
    FOREIGN KEY (statement_id, project_id) REFERENCES olympus.release_rollback_statement(id, project_id),
    FOREIGN KEY (run_id, project_id) REFERENCES olympus.run(id, project_id)
);

CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.release_rollback_statement FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.release_rollback FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();

GRANT SELECT, INSERT ON olympus.release_rollback_statement, olympus.release_rollback TO olympus_app;

-- A rollback approval binds no candidate.
ALTER TABLE olympus.release_approval ALTER COLUMN candidate_id DROP NOT NULL;
ALTER TABLE olympus.release_approval ADD CONSTRAINT release_approval_binding CHECK ((action = 'deploy') = (candidate_id IS NOT NULL));
