ALTER TABLE olympus.project_repository ADD COLUMN auto_merge boolean NOT NULL DEFAULT false;

CREATE TABLE olympus.candidate_merge (
    run_id uuid PRIMARY KEY,
    project_id uuid NOT NULL,
    verdict_id uuid NOT NULL,
    head_sha text NOT NULL CHECK (head_sha ~ '^[0-9a-f]{40}$'),
    merge_owned_at timestamptz,
    merged_sha text CHECK (merged_sha ~ '^[0-9a-f]{40}$'),
    merged_tree_sha text CHECK (merged_tree_sha ~ '^[0-9a-f]{40}$'),
    candidate_started_at timestamptz,
    build_sent_at timestamptz,
    created_at timestamptz NOT NULL,
    FOREIGN KEY (run_id, project_id) REFERENCES olympus.run(id, project_id),
    FOREIGN KEY (verdict_id, project_id) REFERENCES olympus.verification_verdict(id, project_id)
);
GRANT SELECT, INSERT, UPDATE ON olympus.candidate_merge TO olympus_app;
