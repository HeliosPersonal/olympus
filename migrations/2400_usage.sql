-- Provider usage, Job charges and prices (agent-delivery/T9).

ALTER TABLE olympus.provider_account
    ADD COLUMN monthly_fee_usd_micros bigint NULL
        CHECK (monthly_fee_usd_micros BETWEEN 0 AND 1000000000000),
    ADD COLUMN quota_reset_at timestamptz NULL;

-- Parking and reservation read the newest Job of a step.
CREATE INDEX agent_job_step_id_created_at_idx ON olympus.agent_job (step_id, created_at);

CREATE TABLE olympus.pricing_revision (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    revision int NOT NULL CHECK (revision >= 1),
    models jsonb NOT NULL,
    published_by text NOT NULL,
    published_at timestamptz NOT NULL,
    UNIQUE (project_id, revision)
);

-- Written when a Job that may have run is closed.
CREATE TABLE olympus.job_charge (
    attempt_id uuid PRIMARY KEY,
    project_id uuid NOT NULL,
    run_id uuid NOT NULL,
    role text NOT NULL,
    elapsed_ms bigint NOT NULL CHECK (elapsed_ms >= 0),
    share_usd_micros bigint NULL CHECK (share_usd_micros >= 0),
    exhaustion text NULL CHECK (exhaustion IN ('quota','turns','wall_time')),
    recorded_at timestamptz NOT NULL,
    FOREIGN KEY (attempt_id, project_id) REFERENCES olympus.attempt(id, project_id),
    FOREIGN KEY (run_id, project_id) REFERENCES olympus.run(id, project_id)
);
CREATE INDEX job_charge_run_id_idx ON olympus.job_charge(run_id);

CREATE TABLE olympus.attempt_usage (
    attempt_id uuid PRIMARY KEY,
    project_id uuid NOT NULL,
    run_id uuid NOT NULL,
    role text NULL,
    billing_mode text NOT NULL CHECK (billing_mode IN ('subscription','api_key')),
    model text NOT NULL CHECK (char_length(model) <= 200),
    turn_count int NOT NULL CHECK (turn_count >= 0),
    complete bool NOT NULL,
    input_tokens bigint NULL CHECK (input_tokens BETWEEN 0 AND 1000000000000),
    output_tokens bigint NULL CHECK (output_tokens BETWEEN 0 AND 1000000000000),
    cache_read_tokens bigint NULL CHECK (cache_read_tokens BETWEEN 0 AND 1000000000000),
    cache_write_tokens bigint NULL CHECK (cache_write_tokens BETWEEN 0 AND 1000000000000),
    pricing_revision int NULL,
    estimate_usd_micros bigint NULL,
    exhaustion text NULL CHECK (exhaustion = 'tokens'),
    recorded_at timestamptz NOT NULL,
    CHECK ((input_tokens IS NULL) = (output_tokens IS NULL)),
    CHECK (NOT complete OR (input_tokens IS NOT NULL AND cache_read_tokens IS NOT NULL
        AND cache_write_tokens IS NOT NULL)),
    CHECK ((estimate_usd_micros IS NULL) = (pricing_revision IS NULL)),
    CHECK (estimate_usd_micros IS NULL OR input_tokens IS NOT NULL),
    FOREIGN KEY (attempt_id, project_id) REFERENCES olympus.attempt(id, project_id),
    FOREIGN KEY (run_id, project_id) REFERENCES olympus.run(id, project_id),
    FOREIGN KEY (project_id, pricing_revision)
        REFERENCES olympus.pricing_revision(project_id, revision)
);
CREATE INDEX attempt_usage_run_id_idx ON olympus.attempt_usage(run_id);

CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.pricing_revision FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.job_charge FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.attempt_usage FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
GRANT SELECT, INSERT ON olympus.pricing_revision, olympus.job_charge, olympus.attempt_usage TO olympus_app;
