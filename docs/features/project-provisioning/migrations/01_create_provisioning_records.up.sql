CREATE TABLE provision_plans (
  workspace_id TEXT NOT NULL, plan_id TEXT NOT NULL, project_slug TEXT NOT NULL,
  template_version TEXT NOT NULL, compiled_plan_json TEXT NOT NULL CHECK (json_valid(compiled_plan_json)),
  fingerprint TEXT NOT NULL, expected_revision INTEGER NOT NULL CHECK (expected_revision >= 0),
  state TEXT NOT NULL CHECK (state IN ('preview', 'queued', 'running', 'retryable', 'blocked', 'completed', 'expired')),
  expires_at TEXT NOT NULL, PRIMARY KEY (workspace_id, plan_id)
);
CREATE UNIQUE INDEX provision_claimed_slug ON provision_plans(workspace_id, project_slug)
  WHERE state IN ('queued', 'running', 'retryable', 'blocked', 'completed');
CREATE TABLE provision_steps (
  workspace_id TEXT NOT NULL, plan_id TEXT NOT NULL,
  step_key TEXT NOT NULL CHECK (step_key IN ('reserve', 'repository', 'helios-proposal', 'register')),
  state TEXT NOT NULL CHECK (state IN ('pending', 'running', 'reconcile', 'complete', 'retryable', 'blocked')),
  provider_locator TEXT, failure_kind TEXT, lease_until TEXT,
  PRIMARY KEY (workspace_id, plan_id, step_key),
  FOREIGN KEY (workspace_id, plan_id) REFERENCES provision_plans(workspace_id, plan_id)
);
CREATE INDEX provision_steps_by_lease ON provision_steps(state, lease_until);
CREATE TABLE provisioning_stage_handoffs (
  workspace_id TEXT NOT NULL, plan_id TEXT NOT NULL, candidate_digest TEXT NOT NULL,
  task_id TEXT NOT NULL, run_id TEXT NOT NULL, target_revision TEXT NOT NULL CHECK (length(target_revision) > 0),
  smoke_profile_id TEXT NOT NULL, smoke_profile_revision TEXT NOT NULL,
  delivery_request_id TEXT, staging_evidence_id TEXT,
  state TEXT NOT NULL CHECK (state IN ('waiting','requested','verified','blocked')),
  CHECK (state <> 'verified' OR staging_evidence_id IS NOT NULL),
  PRIMARY KEY (workspace_id, plan_id, candidate_digest),
  UNIQUE (workspace_id, task_id), UNIQUE (workspace_id, run_id),
  FOREIGN KEY (workspace_id, plan_id) REFERENCES provision_plans(workspace_id, plan_id)
);
