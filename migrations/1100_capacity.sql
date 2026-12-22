-- Installation-wide cap of concurrent agent Jobs; no effective cap until the owner sets one.
CREATE TABLE olympus.capacity (
    scope text PRIMARY KEY CHECK (scope = 'agent_jobs'),
    max_active int NOT NULL CHECK (max_active BETWEEN 0 AND 1000),
    updated_by text NOT NULL,
    updated_at timestamptz NOT NULL
);
INSERT INTO olympus.capacity (scope, max_active, updated_by, updated_at)
VALUES ('agent_jobs', 1000, 'migration', timestamptz 'epoch');
GRANT SELECT, INSERT, UPDATE ON olympus.capacity TO olympus_app;
