CREATE TYPE olympus.receipt_outcome AS ENUM ('succeeded', 'failed', 'rejected', 'gate_passed', 'gate_failed');
CREATE TYPE olympus.operation_state AS ENUM ('reserved', 'dispatched', 'confirmed', 'uncertain', 'failed');
CREATE TYPE olympus.finding_severity AS ENUM ('info', 'warning', 'blocking');

CREATE TABLE olympus.step_receipt (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    run_id uuid NOT NULL,
    step_id uuid NOT NULL,
    attempt_id uuid NOT NULL UNIQUE,
    fencing_token bigint NOT NULL,
    outcome olympus.receipt_outcome NOT NULL,
    failure_class text CHECK (failure_class IN ('transient', 'permanent', 'quota_exhausted', 'auth_expired')),
    detail jsonb NOT NULL DEFAULT '{}',
    recorded_at timestamptz NOT NULL,
    FOREIGN KEY (run_id, project_id) REFERENCES olympus.run(id, project_id),
    FOREIGN KEY (step_id, project_id) REFERENCES olympus.step(id, project_id),
    FOREIGN KEY (attempt_id, project_id) REFERENCES olympus.attempt(id, project_id),
    CHECK ((outcome = 'failed') = (failure_class IS NOT NULL))
);
CREATE TABLE olympus.step_receipt_artifact (
    receipt_id uuid NOT NULL REFERENCES olympus.step_receipt(id),
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    artifact_id uuid NOT NULL,
    name text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 255),
    PRIMARY KEY (receipt_id, name)
);
CREATE TABLE olympus.finding (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    run_id uuid NOT NULL,
    step_id uuid,
    attempt_id uuid,
    kind text NOT NULL,
    severity olympus.finding_severity NOT NULL,
    summary text NOT NULL CHECK (char_length(summary) <= 500),
    detail jsonb NOT NULL DEFAULT '{}',
    created_at timestamptz NOT NULL,
    FOREIGN KEY (run_id, project_id) REFERENCES olympus.run(id, project_id),
    FOREIGN KEY (step_id, project_id) REFERENCES olympus.step(id, project_id),
    FOREIGN KEY (attempt_id, project_id) REFERENCES olympus.attempt(id, project_id)
);
CREATE TABLE olympus.operation (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    run_id uuid NOT NULL,
    step_id uuid NOT NULL,
    operation_key text NOT NULL,
    kind text NOT NULL,
    expected_resource_revision text,
    state olympus.operation_state NOT NULL DEFAULT 'reserved',
    request jsonb NOT NULL,
    result jsonb,
    created_at timestamptz NOT NULL,
    updated_at timestamptz NOT NULL,
    FOREIGN KEY (run_id, project_id) REFERENCES olympus.run(id, project_id),
    FOREIGN KEY (step_id, project_id) REFERENCES olympus.step(id, project_id),
    UNIQUE (project_id, operation_key)
);
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.step_receipt FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.step_receipt_artifact FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.finding FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
GRANT SELECT, INSERT ON olympus.step_receipt, olympus.step_receipt_artifact, olympus.finding TO olympus_app;
GRANT SELECT, INSERT, UPDATE ON olympus.operation TO olympus_app;
