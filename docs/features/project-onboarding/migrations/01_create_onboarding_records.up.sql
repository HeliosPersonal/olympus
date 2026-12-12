CREATE TABLE onboarding_previews (
  workspace_id TEXT NOT NULL, preview_id TEXT NOT NULL,
  repository_id TEXT NOT NULL, base_ref TEXT NOT NULL CHECK (base_ref GLOB 'refs/heads/?*'),
  discovery_sha TEXT NOT NULL, inventory_json TEXT NOT NULL CHECK (json_valid(inventory_json)),
  expected_revision INTEGER NOT NULL CHECK (expected_revision >= 0),
  expires_at TEXT NOT NULL, state TEXT NOT NULL CHECK (state IN ('review', 'confirmed', 'expired')),
  project_id TEXT,
  PRIMARY KEY (workspace_id, preview_id)
);
CREATE INDEX onboarding_previews_by_expiry ON onboarding_previews(expires_at);
CREATE TABLE repository_registrations (
  workspace_id TEXT NOT NULL, repository_id TEXT NOT NULL, project_id TEXT NOT NULL,
  base_ref TEXT NOT NULL CHECK (base_ref GLOB 'refs/heads/?*'), discovery_sha TEXT NOT NULL,
  bindings_json TEXT NOT NULL CHECK (json_valid(bindings_json)),
  PRIMARY KEY (workspace_id, repository_id), UNIQUE (workspace_id, project_id)
);
