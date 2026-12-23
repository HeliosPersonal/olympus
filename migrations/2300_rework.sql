CREATE TABLE olympus.qa_check_review (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL,
    run_id uuid NOT NULL,
    verdict_id uuid NOT NULL,
    reviewer_attempt_id uuid NOT NULL,
    approved boolean NOT NULL,
    rationale text NOT NULL CHECK (char_length(rationale) BETWEEN 10 AND 1000),
    recorded_at timestamptz NOT NULL,
    FOREIGN KEY (run_id, project_id) REFERENCES olympus.run(id, project_id),
    FOREIGN KEY (verdict_id, project_id) REFERENCES olympus.verification_verdict(id, project_id),
    FOREIGN KEY (reviewer_attempt_id, project_id) REFERENCES olympus.attempt(id, project_id),
    UNIQUE (verdict_id),
    UNIQUE (id, project_id)
);
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.qa_check_review FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
GRANT SELECT, INSERT ON olympus.qa_check_review TO olympus_app;

CREATE TABLE olympus.rework_decision (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL,
    run_id uuid NOT NULL,
    gate_step_id uuid NOT NULL,
    node_key text NOT NULL,
    verdict_id uuid,
    category text CHECK (category IN ('implementation', 'qa', 'environment', 'requirement')),
    route text NOT NULL CHECK (route IN ('pass', 'developer', 'qa', 'ci_developer', 'blocked_requirement', 'blocked_ambiguous', 'blocked_qa_review', 'blocked_environment', 'blocked_scope_change', 'blocked_budget', 'blocked_ci')),
    reason text NOT NULL CHECK (char_length(reason) <= 500),
    review_id uuid,
    created_at timestamptz NOT NULL,
    FOREIGN KEY (run_id, project_id) REFERENCES olympus.run(id, project_id),
    FOREIGN KEY (gate_step_id, project_id) REFERENCES olympus.step(id, project_id),
    FOREIGN KEY (verdict_id, project_id) REFERENCES olympus.verification_verdict(id, project_id),
    FOREIGN KEY (review_id, project_id) REFERENCES olympus.qa_check_review(id, project_id),
    UNIQUE (gate_step_id)
);
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.rework_decision FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
GRANT SELECT, INSERT ON olympus.rework_decision TO olympus_app;

CREATE TABLE olympus.finding_link (
    finding_id uuid PRIMARY KEY REFERENCES olympus.finding(id),
    project_id uuid NOT NULL,
    run_id uuid NOT NULL,
    linked_task_id uuid NOT NULL,
    title text NOT NULL,
    created_at timestamptz NOT NULL,
    FOREIGN KEY (run_id, project_id) REFERENCES olympus.run(id, project_id),
    FOREIGN KEY (linked_task_id, project_id) REFERENCES olympus.task(id, project_id),
    UNIQUE (run_id, title)
);
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.finding_link FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
GRANT SELECT, INSERT ON olympus.finding_link TO olympus_app;

CREATE TABLE olympus.project_repository (
    project_id uuid PRIMARY KEY REFERENCES olympus.project(id),
    repository text NOT NULL CHECK (repository ~ '^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$'),
    ci_workflow text NOT NULL CHECK (ci_workflow ~ '^[A-Za-z0-9_.-]+\.ya?ml$'),
    updated_at timestamptz NOT NULL
);
GRANT SELECT, INSERT, UPDATE ON olympus.project_repository TO olympus_app;
