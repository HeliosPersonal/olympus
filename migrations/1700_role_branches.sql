CREATE TABLE olympus.role_branch (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    run_id uuid NOT NULL,
    role text NOT NULL CHECK (role IN ('developer', 'qa')),
    branch text NOT NULL CHECK (branch ~ '^olympus/[a-z0-9-]{1,40}-[0-9a-f]{8}-(developer|qa)$'),
    base_sha text NOT NULL CHECK (base_sha ~ '^[0-9a-f]{40}$'),
    created_by text NOT NULL,
    created_at timestamptz NOT NULL,
    FOREIGN KEY (run_id, project_id) REFERENCES olympus.run(id, project_id),
    CONSTRAINT role_branch_run_id_role_key UNIQUE (run_id, role),
    CONSTRAINT role_branch_project_id_branch_key UNIQUE (project_id, branch),
    UNIQUE (id, project_id)
);
CREATE TABLE olympus.role_branch_head (
    id uuid PRIMARY KEY,
    seq bigint GENERATED ALWAYS AS IDENTITY UNIQUE,
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    role_branch_id uuid NOT NULL,
    head_sha text NOT NULL CHECK (head_sha ~ '^[0-9a-f]{40}$'),
    files_changed int NOT NULL CHECK (files_changed >= 0),
    recorded_by text NOT NULL,
    recorded_at timestamptz NOT NULL,
    FOREIGN KEY (role_branch_id, project_id) REFERENCES olympus.role_branch(id, project_id),
    UNIQUE (role_branch_id, head_sha)
);
CREATE INDEX role_branch_head_role_branch_id_seq_idx ON olympus.role_branch_head (role_branch_id, seq);
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.role_branch FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.role_branch_head FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
GRANT SELECT, INSERT ON olympus.role_branch, olympus.role_branch_head TO olympus_app;
