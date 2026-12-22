-- One row per orchestrator process; rows are never deleted.
CREATE TABLE olympus.orchestrator_instance (
    worker_id text PRIMARY KEY,
    supported_semantics int[] NOT NULL CHECK (cardinality(supported_semantics) >= 1),
    current_semantics int NOT NULL,
    started_at timestamptz NOT NULL,
    last_seen_at timestamptz NOT NULL,
    stopped_at timestamptz NULL
);
GRANT SELECT, INSERT, UPDATE ON olympus.orchestrator_instance TO olympus_app;
