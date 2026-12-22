CREATE TABLE olympus.project_protected_path (
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    pattern text NOT NULL CHECK (char_length(pattern) BETWEEN 2 AND 200),
    added_by text NOT NULL,
    created_at timestamptz NOT NULL,
    PRIMARY KEY (project_id, pattern)
);
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.project_protected_path FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
GRANT SELECT, INSERT ON olympus.project_protected_path TO olympus_app;

CREATE TABLE olympus.tool_grant (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    run_id uuid NOT NULL,
    step_id uuid NOT NULL,
    attempt_id uuid NOT NULL UNIQUE,
    role text NOT NULL CHECK (role IN ('developer', 'qa', 'integration')),
    repository text NOT NULL CHECK (repository ~ '^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$'),
    environments text[] NOT NULL CHECK (environments = ARRAY['ci']),
    operations text[] NOT NULL CHECK (cardinality(operations) >= 1 AND operations <@ ARRAY['git_push','pr_open','pr_update','ci_start']),
    version text NOT NULL CHECK (version ~ '^[0-9a-f]{40}$'),
    issued_by text NOT NULL,
    issued_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL CHECK (expires_at > issued_at),
    revoked_at timestamptz,
    FOREIGN KEY (run_id, project_id) REFERENCES olympus.run(id, project_id),
    FOREIGN KEY (step_id, project_id) REFERENCES olympus.step(id, project_id),
    FOREIGN KEY (attempt_id, project_id) REFERENCES olympus.attempt(id, project_id),
    UNIQUE (id, project_id)
);

CREATE TABLE olympus.tool_call (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    run_id uuid NOT NULL,
    step_id uuid NOT NULL,
    attempt_id uuid NOT NULL,
    grant_id uuid NOT NULL,
    fencing_token bigint NOT NULL,
    request_id text NOT NULL CHECK (request_id ~ '^[A-Za-z0-9._:-]{1,128}$'),
    role text NOT NULL CHECK (role IN ('developer', 'qa', 'integration')),
    operation text NOT NULL CHECK (operation IN ('git_push', 'pr_open', 'pr_update', 'ci_start')),
    repository text NOT NULL CHECK (repository ~ '^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$'),
    request jsonb NOT NULL,
    state text NOT NULL CHECK (state IN ('accepted', 'performing', 'succeeded', 'failed', 'denied')),
    denial_reason text,
    result jsonb,
    evidence_class text NOT NULL DEFAULT 'tool_acknowledgement' CHECK (evidence_class = 'tool_acknowledgement'),
    created_at timestamptz NOT NULL,
    updated_at timestamptz NOT NULL,
    finished_at timestamptz,
    FOREIGN KEY (run_id, project_id) REFERENCES olympus.run(id, project_id),
    FOREIGN KEY (step_id, project_id) REFERENCES olympus.step(id, project_id),
    FOREIGN KEY (attempt_id, project_id) REFERENCES olympus.attempt(id, project_id),
    FOREIGN KEY (grant_id, project_id) REFERENCES olympus.tool_grant(id, project_id),
    UNIQUE (attempt_id, request_id),
    UNIQUE (id, project_id),
    CHECK ((state = 'denied') = (denial_reason IS NOT NULL)),
    CHECK ((state IN ('succeeded', 'failed', 'denied')) = (finished_at IS NOT NULL))
);
CREATE INDEX tool_call_created_at_accepted_idx ON olympus.tool_call (created_at, id) WHERE state = 'accepted';

CREATE TABLE olympus.pull_request (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    run_id uuid NOT NULL,
    role text NOT NULL CHECK (role IN ('developer', 'qa', 'integration')),
    repository text NOT NULL CHECK (repository ~ '^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$'),
    number int NOT NULL CHECK (number >= 1),
    url text NOT NULL,
    head_ref text NOT NULL CHECK (head_ref LIKE 'olympus/%'),
    base_ref text NOT NULL,
    head_sha text NOT NULL CHECK (head_sha ~ '^[0-9a-f]{40}$'),
    state text NOT NULL CHECK (state IN ('open', 'closed', 'merged')),
    check_state text NOT NULL CHECK (check_state IN ('none', 'pending', 'success', 'failure')),
    review_state text NOT NULL CHECK (review_state IN ('none', 'approved', 'changes_requested')),
    flagged_paths text[] NOT NULL,
    flagged_head_sha text NOT NULL CHECK (flagged_head_sha ~ '^[0-9a-f]{40}$'),
    protected_flagged bool GENERATED ALWAYS AS (cardinality(flagged_paths) > 0 OR flagged_head_sha <> head_sha) STORED,
    provider_updated_at timestamptz NOT NULL,
    reconcile_after timestamptz,
    revision bigint NOT NULL DEFAULT 0,
    created_at timestamptz NOT NULL,
    updated_at timestamptz NOT NULL,
    FOREIGN KEY (run_id, project_id) REFERENCES olympus.run(id, project_id),
    UNIQUE (project_id, repository, number),
    UNIQUE (run_id, role),
    UNIQUE (id, project_id)
);
CREATE INDEX pull_request_reconcile_after_due_idx ON olympus.pull_request (reconcile_after, id) WHERE reconcile_after IS NOT NULL;
GRANT SELECT, INSERT, UPDATE ON olympus.tool_grant, olympus.tool_call, olympus.pull_request TO olympus_app;
