CREATE TABLE ops_coverage_roster (
    project_id TEXT NOT NULL,
    environment_id TEXT NOT NULL,
    roster_revision TEXT NOT NULL,
    source_id TEXT NOT NULL,
    service_id TEXT NOT NULL,
    source_category TEXT NOT NULL CHECK (source_category IN ('application', 'workload', 'node', 'gateway', 'data-store', 'platform')),
    expected_interval_ms INTEGER NOT NULL CHECK (expected_interval_ms > 0),
    freshness_limit_ms INTEGER NOT NULL CHECK (freshness_limit_ms >= expected_interval_ms),
    PRIMARY KEY (project_id, environment_id, roster_revision, source_id, service_id)
);

CREATE TABLE ops_observation (
    ledger_offset INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id TEXT NOT NULL,
    environment_id TEXT NOT NULL,
    source_id TEXT NOT NULL,
    source_event_id TEXT NOT NULL,
    service_id TEXT NOT NULL,
    roster_revision TEXT NOT NULL,
    observed_at TEXT NOT NULL,
    received_at TEXT NOT NULL,
    reported_state TEXT NOT NULL CHECK (reported_state IN ('healthy', 'unhealthy', 'unknown')),
    payload_digest TEXT NOT NULL,
    candidate_ref TEXT,
    evidence_ref TEXT,
    UNIQUE (project_id, environment_id, source_id, source_event_id),
    FOREIGN KEY (project_id, environment_id, roster_revision, source_id, service_id)
        REFERENCES ops_coverage_roster (project_id, environment_id, roster_revision, source_id, service_id)
);
CREATE INDEX ops_observation_scope_time ON ops_observation (project_id, environment_id, observed_at);

CREATE TABLE ops_usage_event (
    ledger_offset INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL,
    attempt_ordinal INTEGER NOT NULL CHECK (attempt_ordinal >= 1),
    provider TEXT NOT NULL,
    usage_report_id TEXT NOT NULL,
    billing_unit TEXT NOT NULL,
    report_revision INTEGER NOT NULL CHECK (report_revision >= 1),
    supersedes_report_id TEXT,
    supersedes_revision INTEGER,
    model_id TEXT NOT NULL,
    task_id TEXT NOT NULL,
    role_id TEXT NOT NULL,
    observed_at TEXT NOT NULL,
    received_at TEXT NOT NULL,
    started_at TEXT,
    ended_at TEXT,
    duration_ms INTEGER CHECK (duration_ms >= 0),
    input_tokens INTEGER CHECK (input_tokens >= 0),
    output_tokens INTEGER CHECK (output_tokens >= 0),
    cost_source TEXT NOT NULL CHECK (cost_source IN ('billed', 'estimated', 'unavailable')),
    amount_micros INTEGER CHECK (amount_micros >= 0),
    currency TEXT,
    pricing_revision TEXT,
    CHECK (
        (cost_source = 'unavailable' AND amount_micros IS NULL AND currency IS NULL)
        OR (cost_source IN ('billed', 'estimated') AND amount_micros IS NOT NULL AND length(currency) = 3 AND currency IS NOT NULL)
    ),
    CHECK (cost_source <> 'estimated' OR pricing_revision IS NOT NULL),
    CHECK (
        (report_revision = 1 AND supersedes_report_id IS NULL AND supersedes_revision IS NULL)
        OR (report_revision > 1 AND supersedes_report_id IS NOT NULL
            AND supersedes_revision IS NOT NULL AND supersedes_revision = report_revision - 1)
    ),
    UNIQUE (project_id, run_id, attempt_id, provider, usage_report_id),
    UNIQUE (project_id, run_id, attempt_id, provider, billing_unit, report_revision),
    UNIQUE (project_id, run_id, attempt_id, provider, billing_unit, usage_report_id, report_revision),
    FOREIGN KEY (project_id, run_id, attempt_id, provider, billing_unit, supersedes_report_id, supersedes_revision)
        REFERENCES ops_usage_event (project_id, run_id, attempt_id, provider, billing_unit, usage_report_id, report_revision)
);
CREATE INDEX ops_usage_project_time ON ops_usage_event (project_id, received_at);
CREATE INDEX ops_usage_task_time ON ops_usage_event (project_id, task_id, received_at);

CREATE TRIGGER ops_usage_keep_billed_provenance
BEFORE INSERT ON ops_usage_event
WHEN NEW.cost_source <> 'billed' AND EXISTS (
    SELECT 1 FROM ops_usage_event AS prior
    WHERE prior.project_id = NEW.project_id AND prior.run_id = NEW.run_id
        AND prior.attempt_id = NEW.attempt_id AND prior.provider = NEW.provider
        AND prior.billing_unit = NEW.billing_unit
        AND prior.usage_report_id = NEW.supersedes_report_id
        AND prior.cost_source = 'billed'
)
BEGIN
    SELECT RAISE(ABORT, 'billed usage may only be superseded by billed usage');
END;

CREATE TABLE ops_projection_cursor (
    project_id TEXT NOT NULL,
    projection_type TEXT NOT NULL,
    input_cursor INTEGER NOT NULL CHECK (input_cursor >= 0),
    PRIMARY KEY (project_id, projection_type)
);

CREATE TABLE ops_evidence_link (
    project_id TEXT NOT NULL,
    environment_id TEXT NOT NULL,
    source_id TEXT NOT NULL,
    source_event_id TEXT NOT NULL,
    relation_type TEXT NOT NULL,
    target_id TEXT NOT NULL,
    PRIMARY KEY (project_id, environment_id, source_id, source_event_id, relation_type, target_id),
    FOREIGN KEY (project_id, environment_id, source_id, source_event_id)
        REFERENCES ops_observation (project_id, environment_id, source_id, source_event_id)
);
