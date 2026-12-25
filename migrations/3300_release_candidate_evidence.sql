CREATE TYPE olympus.evidence_kind AS ENUM ('build', 'tests', 'smoke', 'pair');
CREATE TYPE olympus.candidate_state AS ENUM ('collecting', 'complete', 'superseded');

CREATE TABLE olympus.release_target (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    target_id text NOT NULL CHECK (target_id ~ '^[a-z0-9][a-z0-9-]{0,62}$'),
    namespace text NOT NULL,
    deployment text NOT NULL,
    image_repo text NOT NULL,
    public_host text NOT NULL,
    source_repository text NOT NULL,
    source_workflow text NOT NULL,
    deploy_repository text NOT NULL,
    deploy_workflow text NOT NULL,
    base_digest text NULL CHECK (base_digest ~ '^sha256:[0-9a-f]{64}$'),
    created_at timestamptz NOT NULL,
    updated_at timestamptz NOT NULL,
    UNIQUE (project_id, target_id),
    UNIQUE (id, project_id)
);

CREATE TABLE olympus.release_candidate (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL,
    run_id uuid NOT NULL,
    target_id uuid NOT NULL,
    source_sha text NOT NULL CHECK (source_sha ~ '^[0-9a-f]{40}$'),
    image_digest text NOT NULL CHECK (image_digest ~ '^sha256:[0-9a-f]{64}$'),
    target_revision text NULL,
    state olympus.candidate_state NOT NULL DEFAULT 'collecting',
    verification_revision text NULL,
    created_at timestamptz NOT NULL,
    updated_at timestamptz NOT NULL,
    FOREIGN KEY (run_id, project_id) REFERENCES olympus.run(id, project_id),
    FOREIGN KEY (target_id, project_id) REFERENCES olympus.release_target(id, project_id),
    UNIQUE (project_id, target_id, image_digest),
    UNIQUE (id, project_id)
);
CREATE INDEX release_candidate_run_idx ON olympus.release_candidate (project_id, run_id, created_at);

CREATE TABLE olympus.release_evidence (
    id uuid PRIMARY KEY,
    seq bigint GENERATED ALWAYS AS IDENTITY UNIQUE,
    project_id uuid NOT NULL,
    candidate_id uuid NOT NULL,
    kind olympus.evidence_kind NOT NULL,
    source_sha text NOT NULL,
    image_digest text NOT NULL,
    producer_repository text NOT NULL,
    producer_workflow text NOT NULL,
    producer_ref text NOT NULL,
    producer_run_id text NOT NULL,
    producer_run_attempt int NOT NULL,
    status text NOT NULL CHECK (status IN ('passed', 'failed')),
    result jsonb NOT NULL,
    observed_at timestamptz NOT NULL,
    recorded_at timestamptz NOT NULL,
    FOREIGN KEY (candidate_id, project_id) REFERENCES olympus.release_candidate(id, project_id),
    UNIQUE (candidate_id, kind, producer_run_id, producer_run_attempt)
);
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.release_evidence FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();

GRANT SELECT, INSERT, UPDATE ON olympus.release_target, olympus.release_candidate TO olympus_app;
GRANT SELECT, INSERT ON olympus.release_evidence TO olympus_app;
