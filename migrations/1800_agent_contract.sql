-- Agent runtime contract (agent-delivery/T3). Every table is append-only.

CREATE TABLE olympus.role_profile_revision (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    role text NOT NULL CHECK (role IN ('explorer','analyst','developer','qa','oracle')),
    profile_key text NOT NULL CHECK (profile_key ~ '^[a-z][a-z0-9_]{0,62}$'),
    revision int NOT NULL CHECK (revision >= 1),
    client text NOT NULL CHECK (client IN ('claude_code')),
    model text NOT NULL CHECK (char_length(model) BETWEEN 1 AND 100),
    effort text NULL CHECK (effort IN ('low','medium','high')),
    instructions text NOT NULL CHECK (char_length(instructions) BETWEEN 1 AND 32768),
    tools text[] NOT NULL,
    budget jsonb NOT NULL,
    failover jsonb NOT NULL,
    published_by text NOT NULL,
    published_at timestamptz NOT NULL,
    UNIQUE (project_id, profile_key, revision),
    UNIQUE (id, project_id, revision)
);

CREATE TABLE olympus.attempt_pin (
    attempt_id uuid PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    run_id uuid NOT NULL,
    profile_id uuid NOT NULL,
    profile_revision int NOT NULL,
    agents_md_blob_sha text NULL CHECK (agents_md_blob_sha ~ '^[0-9a-f]{40}$'),
    instructions_sha256 bytea NOT NULL CHECK (octet_length(instructions_sha256) = 32),
    envelope_sha256 bytea NOT NULL CHECK (octet_length(envelope_sha256) = 32),
    pinned_at timestamptz NOT NULL,
    FOREIGN KEY (attempt_id, project_id) REFERENCES olympus.attempt(id, project_id),
    FOREIGN KEY (run_id, project_id) REFERENCES olympus.run(id, project_id),
    FOREIGN KEY (profile_id, project_id, profile_revision)
        REFERENCES olympus.role_profile_revision(id, project_id, revision)
);

CREATE TABLE olympus.attempt_client_record (
    attempt_id uuid PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    client text NOT NULL CHECK (client IN ('claude_code')),
    client_version text NOT NULL,
    resolved_model text NOT NULL,
    resolved_model_source text NOT NULL CHECK (resolved_model_source IN ('stream','requested')),
    instructions_sha256 bytea NOT NULL CHECK (octet_length(instructions_sha256) = 32),
    turn_count int NOT NULL CHECK (turn_count >= 0),
    outcome text NOT NULL CHECK (outcome IN ('succeeded','auth_expired','quota_exhausted','invalid_output','configuration','timeout','turn_limit','execution')),
    recorded_at timestamptz NOT NULL,
    FOREIGN KEY (attempt_id, project_id) REFERENCES olympus.attempt(id, project_id)
);

-- Installation-wide: the row with the highest seq of a client is current.
CREATE TABLE olympus.capability_catalogue (
    id uuid PRIMARY KEY,
    seq bigint GENERATED ALWAYS AS IDENTITY UNIQUE,
    client text NOT NULL CHECK (client IN ('claude_code')),
    client_version text NOT NULL,
    features jsonb NOT NULL,
    models jsonb NOT NULL,
    probe_source text NOT NULL CHECK (probe_source IN ('live','replay')),
    probed_at timestamptz NOT NULL
);

CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.role_profile_revision FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.attempt_pin FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.attempt_client_record FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.capability_catalogue FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
GRANT SELECT, INSERT ON olympus.role_profile_revision, olympus.attempt_pin, olympus.attempt_client_record, olympus.capability_catalogue TO olympus_app;
