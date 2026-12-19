CREATE TYPE olympus.member_role AS ENUM ('owner', 'observer');
CREATE TYPE olympus.member_status AS ENUM ('active', 'revoked');
CREATE TABLE olympus.member (
 id uuid PRIMARY KEY, issuer text NOT NULL, subject text NOT NULL,
 display_name text NOT NULL CHECK (char_length(display_name) BETWEEN 1 AND 100),
 role olympus.member_role NOT NULL, status olympus.member_status NOT NULL DEFAULT 'active',
 created_at timestamptz NOT NULL DEFAULT now(), updated_at timestamptz NOT NULL DEFAULT now(), revoked_at timestamptz,
 UNIQUE (issuer, subject)
);
CREATE UNIQUE INDEX member_single_active_owner_key ON olympus.member ((true)) WHERE role = 'owner' AND status = 'active';
CREATE TABLE olympus.project_grant (member_id uuid NOT NULL REFERENCES olympus.member(id), project_id uuid NOT NULL REFERENCES olympus.project(id), created_at timestamptz NOT NULL DEFAULT now(), revoked_at timestamptz, PRIMARY KEY (member_id, project_id));
CREATE TABLE olympus.session (
 id uuid PRIMARY KEY, token_hash bytea NOT NULL UNIQUE, member_id uuid REFERENCES olympus.member(id), pending_issuer text, pending_subject text,
 csrf_token text NOT NULL, auth_time timestamptz NOT NULL, created_at timestamptz NOT NULL DEFAULT now(), expires_at timestamptz NOT NULL, revoked_at timestamptz,
 CHECK (member_id IS NOT NULL OR (pending_issuer IS NOT NULL AND pending_subject IS NOT NULL))
);
CREATE TABLE olympus.login_attempt (state text PRIMARY KEY, nonce text NOT NULL, code_verifier text NOT NULL, return_to text NOT NULL, reauth bool NOT NULL, created_at timestamptz NOT NULL DEFAULT now(), expires_at timestamptz NOT NULL, consumed_at timestamptz);
CREATE TABLE olympus.webhook_delivery (source text NOT NULL, delivery_id text NOT NULL, event text NOT NULL, payload_sha256 bytea NOT NULL, received_at timestamptz NOT NULL DEFAULT now(), PRIMARY KEY(source, delivery_id));
GRANT SELECT, INSERT, UPDATE ON olympus.member, olympus.project_grant, olympus.session, olympus.login_attempt TO olympus_app;
GRANT SELECT, INSERT ON olympus.webhook_delivery TO olympus_app;
