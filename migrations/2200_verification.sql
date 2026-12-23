CREATE TABLE olympus.verification_verdict (
    id uuid PRIMARY KEY,
    seq bigint GENERATED ALWAYS AS IDENTITY UNIQUE,
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    run_id uuid NOT NULL,
    step_id uuid NOT NULL,
    attempt_id uuid NOT NULL,
    task_id uuid NOT NULL,
    analyst_brief_id uuid NOT NULL,
    brief_revision int NOT NULL CHECK (brief_revision >= 1),
    base_sha text NOT NULL CHECK (base_sha ~ '^[0-9a-f]{40}$'),
    developer_sha text NOT NULL CHECK (developer_sha ~ '^[0-9a-f]{40}$'),
    qa_sha text NOT NULL CHECK (qa_sha ~ '^[0-9a-f]{40}$'),
    parent_composed_sha text NULL CHECK (parent_composed_sha ~ '^[0-9a-f]{40}$'),
    composed_commit_sha text NOT NULL CHECK (composed_commit_sha ~ '^[0-9a-f]{40}$'),
    composed_tree_sha text NOT NULL CHECK (composed_tree_sha ~ '^[0-9a-f]{40}$'),
    outcome text NOT NULL CHECK (outcome IN ('pass', 'fail', 'environment')),
    runner_environment text NOT NULL CHECK (char_length(runner_environment) BETWEEN 1 AND 200),
    checks jsonb NOT NULL,
    qa_check_manifest jsonb NOT NULL,
    evidence_artifact_id uuid NOT NULL,
    evidence_sha256 bytea NOT NULL CHECK (octet_length(evidence_sha256) = 32),
    created_by text NOT NULL,
    created_at timestamptz NOT NULL,
    FOREIGN KEY (run_id, project_id) REFERENCES olympus.run(id, project_id),
    FOREIGN KEY (step_id, project_id) REFERENCES olympus.step(id, project_id),
    FOREIGN KEY (attempt_id, project_id) REFERENCES olympus.attempt(id, project_id),
    FOREIGN KEY (task_id, project_id) REFERENCES olympus.task(id, project_id),
    FOREIGN KEY (analyst_brief_id, project_id) REFERENCES olympus.analyst_brief(id, project_id),
    FOREIGN KEY (evidence_artifact_id, project_id) REFERENCES olympus.artifact(id, project_id),
    UNIQUE (id, project_id),
    UNIQUE (run_id, composed_commit_sha),
    UNIQUE NULLS NOT DISTINCT (run_id, parent_composed_sha)
);
CREATE UNIQUE INDEX verification_verdict_inputs_key
    ON olympus.verification_verdict (run_id, analyst_brief_id, developer_sha, qa_sha)
    WHERE outcome <> 'environment';
CREATE INDEX verification_verdict_run_id_seq_idx ON olympus.verification_verdict (run_id, seq);
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.verification_verdict FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
GRANT SELECT, INSERT ON olympus.verification_verdict TO olympus_app;
