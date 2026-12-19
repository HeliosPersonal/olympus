CREATE TYPE olympus.timer_kind AS ENUM ('retry', 'wake', 'wait_timeout');
CREATE TYPE olympus.timer_state AS ENUM ('pending', 'fired', 'cancelled');
CREATE TYPE olympus.signal_kind AS ENUM ('approval', 'callback');
CREATE TYPE olympus.signal_state AS ENUM ('received', 'consumed');

ALTER TABLE olympus.run ADD COLUMN cancel_requested_at timestamptz, ADD COLUMN cancel_reason text;
ALTER TABLE olympus.step ADD COLUMN wait_started_at timestamptz;

CREATE TABLE olympus.timer (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    run_id uuid NOT NULL,
    step_id uuid NOT NULL,
    kind olympus.timer_kind NOT NULL,
    due_at timestamptz NOT NULL,
    state olympus.timer_state NOT NULL DEFAULT 'pending',
    fired_at timestamptz,
    created_at timestamptz NOT NULL,
    FOREIGN KEY (run_id, project_id) REFERENCES olympus.run(id, project_id),
    FOREIGN KEY (step_id, project_id) REFERENCES olympus.step(id, project_id)
);
CREATE UNIQUE INDEX timer_step_id_kind_pending_key ON olympus.timer(step_id, kind) WHERE state = 'pending';
CREATE INDEX timer_due_at_pending_idx ON olympus.timer(due_at) WHERE state = 'pending';

CREATE TABLE olympus.signal (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    run_id uuid NOT NULL,
    node_key text NOT NULL,
    iteration int NOT NULL,
    correlation_id text NOT NULL CHECK (char_length(correlation_id) BETWEEN 1 AND 200),
    kind olympus.signal_kind NOT NULL,
    source text NOT NULL,
    payload jsonb NOT NULL,
    payload_sha256 bytea NOT NULL,
    state olympus.signal_state NOT NULL DEFAULT 'received',
    received_at timestamptz NOT NULL,
    consumed_at timestamptz,
    consumed_step_id uuid,
    FOREIGN KEY (run_id, project_id) REFERENCES olympus.run(id, project_id),
    FOREIGN KEY (consumed_step_id, project_id) REFERENCES olympus.step(id, project_id),
    UNIQUE (run_id, node_key, iteration, correlation_id)
);
GRANT SELECT, INSERT, UPDATE ON olympus.timer, olympus.signal TO olympus_app;
