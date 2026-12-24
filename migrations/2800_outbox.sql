-- Owner notifications and their delivery to Telegram (owner-channel/T3).

CREATE TABLE olympus.outbox (
    id uuid PRIMARY KEY,
    project_id uuid NULL REFERENCES olympus.project(id),
    kind text NOT NULL CHECK (kind IN
        ('decision_needed','production_decision','rollback_decision','run_blocked','quota_parked',
         'run_failed','task_finished','ci_failed','pull_request_opened','decision_resolved',
         'incident','reminder','digest')),
    priority text NOT NULL CHECK (priority IN ('high','low')),
    state text NOT NULL DEFAULT 'pending'
        CHECK (state IN ('pending','delivered','failed','suppressed')),
    dedupe_key text NOT NULL UNIQUE CHECK (char_length(dedupe_key) <= 200),
    -- `step:<uuid>` or `run:<uuid>`.
    decision_key text NULL,
    resolved_at timestamptz NULL,
    payload jsonb NOT NULL
        CHECK (jsonb_typeof(payload) = 'object' AND octet_length(payload::text) <= 4096),
    created_at timestamptz NOT NULL,
    due_at timestamptz NOT NULL,
    available_at timestamptz NOT NULL,
    claimed_until timestamptz NULL,
    attempts int NOT NULL DEFAULT 0,
    last_error text NULL CHECK (char_length(last_error) <= 200),
    delivered_at timestamptz NULL,
    CHECK ((state IN ('delivered','suppressed')) = (delivered_at IS NOT NULL))
);
CREATE INDEX outbox_pending_idx ON olympus.outbox (available_at, created_at)
    WHERE state = 'pending';
CREATE UNIQUE INDEX outbox_open_decision_key ON olympus.outbox (decision_key)
    WHERE resolved_at IS NULL AND kind NOT IN ('decision_resolved','reminder');

CREATE TABLE olympus.telegram_message (
    id uuid PRIMARY KEY,
    outbox_id uuid NOT NULL REFERENCES olympus.outbox(id),
    decision_key text NULL,
    chat_id bigint NOT NULL,
    message_id bigint NOT NULL,
    created_at timestamptz NOT NULL,
    resolved_at timestamptz NULL,
    UNIQUE (chat_id, message_id)
);
CREATE INDEX telegram_message_decision_idx ON olympus.telegram_message (decision_key);

CREATE TABLE olympus.telegram_update (
    update_id bigint PRIMARY KEY,
    processed_at timestamptz NOT NULL
);

GRANT SELECT, INSERT, UPDATE ON olympus.outbox, olympus.telegram_message,
    olympus.telegram_update TO olympus_app;
