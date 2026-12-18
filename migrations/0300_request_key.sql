CREATE TABLE olympus.request_key (
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    scope text NOT NULL,
    key text NOT NULL CHECK (key ~ '^[A-Za-z0-9._:-]{1,128}$'),
    request_hash bytea NOT NULL CHECK (octet_length(request_hash) = 32),
    status_code int NOT NULL,
    response jsonb NOT NULL,
    created_at timestamptz NOT NULL,
    PRIMARY KEY (project_id, scope, key)
);
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.request_key FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
GRANT SELECT, INSERT ON olympus.request_key TO olympus_app;
