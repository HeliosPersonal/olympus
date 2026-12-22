-- Isolated agent Jobs (agent-delivery/T4): accounts, grants, egress allowlists and the Job ledger.

CREATE TABLE olympus.provider_account (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    name text NOT NULL CHECK (name ~ '^[a-z][a-z0-9-]{0,62}$'),
    client text NOT NULL CHECK (client IN ('claude_code')),
    billing_mode text NOT NULL CHECK (billing_mode IN ('subscription')),
    concurrency_limit int NOT NULL CHECK (concurrency_limit = 1),
    -- The name of a Kubernetes Secret. Olympus never reads the Secret.
    secret_ref text NOT NULL UNIQUE
        CHECK (secret_ref ~ '^olympus-provider-[a-z0-9]([a-z0-9-]{0,38}[a-z0-9])?$'),
    status text NOT NULL DEFAULT 'active' CHECK (status IN ('active','disabled','auth_expired')),
    created_at timestamptz NOT NULL,
    updated_at timestamptz NOT NULL,
    UNIQUE (project_id, name),
    UNIQUE (id, project_id)
);

CREATE TABLE olympus.execution_grant (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    namespace text NOT NULL,
    roles text[] NOT NULL CHECK (
        cardinality(roles) >= 1
        AND roles <@ ARRAY['explorer','analyst','developer','qa','oracle']
    ),
    expires_at timestamptz NOT NULL,
    revoked_at timestamptz NULL,
    created_by text NOT NULL,
    created_at timestamptz NOT NULL,
    UNIQUE (id, project_id),
    CHECK (expires_at > created_at)
);

CREATE TABLE olympus.egress_allowlist_revision (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    role text NOT NULL CHECK (role IN ('explorer','analyst','developer','qa','oracle')),
    revision int NOT NULL CHECK (revision >= 1),
    hosts text[] NOT NULL CHECK (cardinality(hosts) BETWEEN 1 AND 100),
    published_by text NOT NULL,
    published_at timestamptz NOT NULL,
    UNIQUE (project_id, role, revision)
);

-- An unfinished row holds its account.
CREATE TABLE olympus.agent_job (
    attempt_id uuid PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    run_id uuid NOT NULL,
    step_id uuid NOT NULL,
    account_id uuid NOT NULL,
    grant_id uuid NOT NULL,
    role text NOT NULL,
    namespace text NOT NULL,
    operation_key text NOT NULL,
    job_name text NOT NULL UNIQUE,
    egress_revision int NOT NULL,
    input_artifact_ids uuid[] NOT NULL,
    state text NOT NULL CHECK (state IN ('reserved','uncertain','submitted','finished')),
    outcome text NULL,
    created_at timestamptz NOT NULL,
    updated_at timestamptz NOT NULL,
    finished_at timestamptz NULL,
    UNIQUE (project_id, operation_key),
    CHECK ((state = 'finished') = (outcome IS NOT NULL AND finished_at IS NOT NULL)),
    FOREIGN KEY (attempt_id, project_id) REFERENCES olympus.attempt(id, project_id),
    FOREIGN KEY (run_id, project_id) REFERENCES olympus.run(id, project_id),
    FOREIGN KEY (step_id, project_id) REFERENCES olympus.step(id, project_id),
    FOREIGN KEY (account_id, project_id) REFERENCES olympus.provider_account(id, project_id),
    FOREIGN KEY (grant_id, project_id) REFERENCES olympus.execution_grant(id, project_id)
);
CREATE INDEX agent_job_account_id_open_idx ON olympus.agent_job(account_id) WHERE state <> 'finished';
CREATE INDEX agent_job_step_id_open_idx ON olympus.agent_job(step_id) WHERE state <> 'finished';

CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.egress_allowlist_revision FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
GRANT SELECT, INSERT ON olympus.egress_allowlist_revision TO olympus_app;
GRANT SELECT, INSERT, UPDATE ON olympus.provider_account, olympus.execution_grant, olympus.agent_job TO olympus_app;
