CREATE TABLE olympus.release_observation (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL,
    run_id uuid NOT NULL,
    operation_id uuid NOT NULL REFERENCES olympus.operation(id),
    target_id uuid NOT NULL,
    candidate_id uuid NULL,
    source_sha text NOT NULL CHECK (source_sha ~ '^[0-9a-f]{40}$'),
    generation bigint NOT NULL,
    image_digest text NOT NULL CHECK (image_digest ~ '^sha256:[0-9a-f]{64}$'),
    rollout_completed_at timestamptz NOT NULL,
    window_start timestamptz NOT NULL,
    ends_at timestamptz NOT NULL,
    started_at timestamptz NOT NULL,
    status text NOT NULL DEFAULT 'observing' CHECK (status IN ('observing', 'healthy', 'finding', 'unknown')),
    status_reason text NULL,
    closed_at timestamptz NULL,
    FOREIGN KEY (run_id, project_id) REFERENCES olympus.run(id, project_id),
    FOREIGN KEY (target_id, project_id) REFERENCES olympus.release_target(id, project_id),
    UNIQUE (project_id, operation_id),
    UNIQUE (id, project_id),
    CHECK ((status = 'observing') = (closed_at IS NULL))
);

CREATE TABLE olympus.release_signal_sample (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL,
    observation_id uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN ('generation', 'restarts', 'error_ratio')),
    observed_at timestamptz NOT NULL,
    value double precision NOT NULL,
    series text NOT NULL DEFAULT '',
    FOREIGN KEY (observation_id, project_id) REFERENCES olympus.release_observation(id, project_id),
    UNIQUE (observation_id, kind, observed_at, series)
);
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.release_signal_sample FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();

CREATE TABLE olympus.release_incident (
    observation_id uuid PRIMARY KEY,
    project_id uuid NOT NULL,
    target_id uuid NOT NULL,
    finding_id uuid NOT NULL REFERENCES olympus.finding(id),
    task_id uuid NULL,
    suppressed_reason text NULL CHECK (suppressed_reason = 'open_incident_exists'),
    created_at timestamptz NOT NULL,
    FOREIGN KEY (observation_id, project_id) REFERENCES olympus.release_observation(id, project_id),
    FOREIGN KEY (task_id, project_id) REFERENCES olympus.task(id, project_id),
    CHECK ((task_id IS NULL) <> (suppressed_reason IS NULL))
);

GRANT SELECT, INSERT, UPDATE ON olympus.release_observation, olympus.release_incident TO olympus_app;
GRANT SELECT, INSERT ON olympus.release_signal_sample TO olympus_app;
