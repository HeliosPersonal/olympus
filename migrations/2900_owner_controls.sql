-- Bot preferences, the Telegram pause and single-use action tokens (owner-channel/T4).

CREATE TYPE olympus.bot_action_kind AS ENUM ('pause_run', 'cancel_run_ask', 'cancel_run', 'dismiss');

-- No row means the defaults.
CREATE TABLE olympus.owner_preference (
    member_id uuid PRIMARY KEY REFERENCES olympus.member(id),
    locale text NOT NULL DEFAULT 'en' CHECK (locale IN ('en', 'uk')),
    timezone text NOT NULL DEFAULT 'UTC' CHECK (char_length(timezone) BETWEEN 1 AND 64),
    quiet_start time NOT NULL DEFAULT '22:00',
    quiet_end time NOT NULL DEFAULT '08:00',
    digest_time time NOT NULL DEFAULT '08:00',
    updated_at timestamptz NOT NULL
);

CREATE TABLE olympus.owner_pause (
    scope text PRIMARY KEY CHECK (scope = 'agent_jobs'),
    previous_max_active int NOT NULL CHECK (previous_max_active BETWEEN 0 AND 1000),
    active bool NOT NULL,
    paused_at timestamptz NOT NULL,
    paused_by text NOT NULL,
    resumed_at timestamptz NULL
);

CREATE TABLE olympus.bot_action (
    id uuid PRIMARY KEY,
    -- SHA-256 of the token; the token itself is never stored.
    token_hash bytea NOT NULL UNIQUE CHECK (octet_length(token_hash) = 32),
    member_id uuid NOT NULL REFERENCES olympus.member(id),
    chat_id bigint NOT NULL,
    decision_key text NOT NULL,
    action olympus.bot_action_kind NOT NULL,
    target jsonb NOT NULL,
    expected_revision text NOT NULL,
    created_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL,
    used_at timestamptz NULL,
    used_by_update bigint NULL,
    result text NULL CHECK (result IN ('applied', 'duplicate', 'stale', 'rejected'))
);
CREATE INDEX bot_action_decision_idx ON olympus.bot_action (decision_key);

GRANT SELECT, INSERT, UPDATE ON olympus.owner_preference, olympus.owner_pause,
    olympus.bot_action TO olympus_app;
