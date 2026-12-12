CREATE TABLE operational_incidents (
  workspace_id TEXT NOT NULL, incident_id TEXT NOT NULL, project_id TEXT NOT NULL,
  environment TEXT NOT NULL, rule_id TEXT NOT NULL, normalized_fingerprint TEXT NOT NULL,
  version_key TEXT NOT NULL, first_seen TEXT NOT NULL, last_seen TEXT NOT NULL,
  sample_count INTEGER NOT NULL CHECK (sample_count >= 0),
  state TEXT NOT NULL CHECK (state IN ('unverified','verified','linked')),
  evidence_refs_json TEXT NOT NULL CHECK (json_valid(evidence_refs_json)), linked_task_id TEXT,
  CHECK (state <> 'linked' OR linked_task_id IS NOT NULL),
  PRIMARY KEY (workspace_id, incident_id),
  UNIQUE(workspace_id, project_id, environment, rule_id, normalized_fingerprint, version_key),
  UNIQUE(workspace_id, linked_task_id)
);
CREATE INDEX operational_incidents_by_recent ON operational_incidents(workspace_id, project_id, environment, last_seen);
CREATE TABLE operational_signal_receipts (
  workspace_id TEXT NOT NULL, source_id TEXT NOT NULL, event_id TEXT NOT NULL,
  payload_digest TEXT NOT NULL, incident_id TEXT NOT NULL, received_at TEXT NOT NULL,
  PRIMARY KEY(workspace_id, source_id, event_id),
  FOREIGN KEY(workspace_id, incident_id) REFERENCES operational_incidents(workspace_id, incident_id)
);
