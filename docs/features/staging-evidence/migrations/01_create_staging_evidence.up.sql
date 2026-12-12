-- Apply after the durable execution pair with foreign keys enabled.
CREATE TABLE delivery_intents (
    intent_id TEXT PRIMARY KEY NOT NULL,
    run_id TEXT NOT NULL,
    operation_key TEXT NOT NULL UNIQUE,
    project_id TEXT NOT NULL,
    environment TEXT NOT NULL,
    namespace TEXT NOT NULL,
    target_revision TEXT NOT NULL,
    source_sha TEXT NOT NULL,
    image_digest TEXT NOT NULL,
    desired_commit TEXT NOT NULL,
    workflow_run_id TEXT,
    status TEXT NOT NULL,
    FOREIGN KEY (run_id, project_id) REFERENCES runs (run_id, project_id) ON DELETE RESTRICT,
    UNIQUE (intent_id, run_id)
);

CREATE INDEX staging_intents_by_run ON delivery_intents (run_id, environment);

CREATE TABLE verified_delivery_evidence (
    evidence_ref TEXT PRIMARY KEY NOT NULL,
    intent_id TEXT NOT NULL REFERENCES delivery_intents (intent_id) ON DELETE RESTRICT,
    producer_workflow_run_id TEXT NOT NULL,
    observed_digest TEXT,
    target_generation TEXT,
    rollout_json TEXT NOT NULL CHECK (json_valid(rollout_json)),
    smoke_json TEXT CHECK (smoke_json IS NULL OR json_valid(smoke_json)),
    captured_at INTEGER NOT NULL,
    UNIQUE (evidence_ref, intent_id, target_generation),
    CHECK (coalesce(json_extract(rollout_json, '$.status'), '') IN ('verified', 'failed', 'unknown')),
    CHECK (json_extract(rollout_json, '$.status') <> 'verified'
        OR (observed_digest IS NOT NULL AND target_generation IS NOT NULL))
);

CREATE INDEX staging_delivery_evidence_by_intent ON verified_delivery_evidence (intent_id, captured_at);

CREATE TABLE staging_evidence (
    staging_evidence_id TEXT PRIMARY KEY NOT NULL,
    run_id TEXT NOT NULL,
    intent_id TEXT NOT NULL,
    policy_revision TEXT NOT NULL,
    smoke_profile_id TEXT,
    smoke_profile_revision TEXT,
    smoke_ref TEXT,
    observation_ref TEXT,
    delivery_evidence_ref TEXT,
    target_generation TEXT,
    verdict TEXT NOT NULL CHECK (verdict IN ('pending', 'ready', 'blocked', 'inconclusive')),
    created_at INTEGER NOT NULL,
    FOREIGN KEY (intent_id, run_id) REFERENCES delivery_intents (intent_id, run_id) ON DELETE RESTRICT,
    FOREIGN KEY (delivery_evidence_ref, intent_id, target_generation)
        REFERENCES verified_delivery_evidence (evidence_ref, intent_id, target_generation) ON DELETE RESTRICT,
    UNIQUE (staging_evidence_id, run_id),
    CHECK (verdict <> 'ready' OR (smoke_profile_id IS NOT NULL AND smoke_profile_revision IS NOT NULL
        AND smoke_ref IS NOT NULL AND observation_ref IS NOT NULL
        AND delivery_evidence_ref IS NOT NULL AND target_generation IS NOT NULL))
);

CREATE INDEX staging_verdicts_by_run ON staging_evidence (run_id, created_at);

CREATE TABLE staging_samples (
    evidence_id TEXT NOT NULL REFERENCES staging_evidence (staging_evidence_id) ON DELETE RESTRICT,
    signal_id TEXT NOT NULL,
    event_id TEXT NOT NULL,
    observed_at INTEGER NOT NULL,
    observed_digest TEXT NOT NULL,
    target_generation TEXT NOT NULL,
    outcome TEXT NOT NULL,
    PRIMARY KEY (evidence_id, signal_id, event_id)
);

CREATE TRIGGER staging_samples_match_evidence
BEFORE INSERT ON staging_samples
WHEN NOT EXISTS (
    SELECT 1
    FROM staging_evidence AS stage
    JOIN verified_delivery_evidence AS delivery ON delivery.evidence_ref = stage.delivery_evidence_ref
    JOIN delivery_intents AS intent ON intent.intent_id = stage.intent_id
    WHERE stage.staging_evidence_id = NEW.evidence_id
        AND stage.target_generation = NEW.target_generation
        AND intent.image_digest = NEW.observed_digest
        AND delivery.observed_digest = NEW.observed_digest
        AND json_extract(delivery.rollout_json, '$.status') = 'verified'
)
BEGIN
    SELECT RAISE(ABORT, 'staging sample does not match verified evidence');
END;
