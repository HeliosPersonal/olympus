-- The owner's Telegram binding and the channel health (owner-channel/T2).

CREATE TYPE olympus.telegram_binding_state AS ENUM ('pending', 'active', 'revoked');

CREATE TABLE olympus.telegram_link_code (
    id uuid PRIMARY KEY,
    member_id uuid NOT NULL REFERENCES olympus.member(id),
    -- SHA-256 of the code; the code itself is never stored.
    code_hash bytea NOT NULL UNIQUE CHECK (octet_length(code_hash) = 32),
    created_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL CHECK (expires_at = created_at + interval '10 minutes'),
    used_at timestamptz NULL,
    superseded_at timestamptz NULL,
    binding_id uuid NULL
);

CREATE TABLE olympus.telegram_binding (
    id uuid PRIMARY KEY,
    member_id uuid NOT NULL REFERENCES olympus.member(id),
    telegram_user_id bigint NOT NULL CHECK (telegram_user_id > 0),
    chat_id bigint NOT NULL CHECK (chat_id > 0),
    telegram_name text NOT NULL CHECK (char_length(telegram_name) BETWEEN 1 AND 100),
    state olympus.telegram_binding_state NOT NULL,
    created_at timestamptz NOT NULL,
    confirmed_at timestamptz NULL,
    revoked_at timestamptz NULL,
    revoked_by text NULL,
    updated_at timestamptz NOT NULL,
    CHECK ((state = 'pending' AND confirmed_at IS NULL AND revoked_at IS NULL)
        OR (state = 'active' AND confirmed_at IS NOT NULL AND revoked_at IS NULL)
        OR (state = 'revoked' AND revoked_at IS NOT NULL))
);
-- One live binding per installation (ARCH-28).
CREATE UNIQUE INDEX telegram_binding_single_live_key ON olympus.telegram_binding ((true))
    WHERE state IN ('pending','active');
CREATE INDEX telegram_binding_live_user_idx ON olympus.telegram_binding (telegram_user_id)
    WHERE state IN ('pending','active');

CREATE TABLE olympus.telegram_channel_state (
    scope text PRIMARY KEY CHECK (scope = 'telegram'),
    state text NOT NULL CHECK (state IN ('unknown','ok','degraded','unavailable')),
    reason text NULL CHECK (reason IN
        ('blocked_by_user','foreign_webhook','polling_conflict','telegram_unreachable')),
    detail text NULL CHECK (char_length(detail) <= 200),
    updated_at timestamptz NOT NULL
);
INSERT INTO olympus.telegram_channel_state (scope, state, reason, detail, updated_at)
    VALUES ('telegram', 'unknown', NULL, NULL, timestamptz 'epoch');

GRANT SELECT, INSERT, UPDATE ON olympus.telegram_link_code, olympus.telegram_binding,
    olympus.telegram_channel_state TO olympus_app;
