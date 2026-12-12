# Data model — durable-execution

## Entities

Proposed schema: runs(workspace_id, run_id, task_id, project_id, workflow_revision, config_json, source_sha, status, idempotency_key, actor_id, created_at), steps(run_id, step_id, status, ordinal), attempts(run_id, step_id, attempt_no, lease_id, lease_until, operation_key, checkpoint_ref, usage_json, outcome), run_events(run_id, seq, kind, recorded_at, payload_json), run_artifacts(run_id, ref, digest, media_type, recorded_at). Unique (workspace_id, idempotency_key), (run_id, step_id, attempt_no), (run_id, seq), and operation_key; lease selection indexed on status and deadline. Artifact refs are server-generated and project scoped.

## Migration and lifecycle

Create additive structures first. On rollback, disable writers and preserve evidence for export. Measure retention requirements before deletion. Workspace checks apply to every read and write.
