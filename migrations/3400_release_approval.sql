CREATE TYPE olympus.release_approval_event_kind AS ENUM ('consumed', 'revoked');

CREATE TABLE olympus.release_approval (
    approval_id uuid PRIMARY KEY REFERENCES olympus.approval(id),
    project_id uuid NOT NULL,
    run_id uuid NOT NULL,
    candidate_id uuid NOT NULL,
    action text NOT NULL DEFAULT 'deploy' CHECK (action IN ('deploy', 'rollback')),
    target text NOT NULL,
    image_digest text NOT NULL CHECK (image_digest ~ '^sha256:[0-9a-f]{64}$'),
    source_sha text NOT NULL CHECK (source_sha ~ '^[0-9a-f]{40}$'),
    verification_revision text NOT NULL,
    target_revision text NULL,
    operation_key text NOT NULL,
    decided_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL,
    FOREIGN KEY (run_id, project_id) REFERENCES olympus.run(id, project_id),
    FOREIGN KEY (candidate_id, project_id) REFERENCES olympus.release_candidate(id, project_id),
    UNIQUE (project_id, operation_key)
);

CREATE TABLE olympus.release_approval_event (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    approval_id uuid NOT NULL REFERENCES olympus.release_approval(approval_id),
    kind olympus.release_approval_event_kind NOT NULL,
    workflow_run_id text NULL,
    workflow_run_attempt int NULL,
    reason text NULL CHECK (char_length(reason) <= 500),
    actor text NOT NULL,
    recorded_at timestamptz NOT NULL,
    UNIQUE (approval_id, kind)
);

CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.release_approval FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.release_approval_event FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();

GRANT SELECT, INSERT ON olympus.release_approval, olympus.release_approval_event TO olympus_app;
