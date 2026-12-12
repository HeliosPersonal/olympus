# Data model — staging-evidence

## Entities

Proposed records: delivery_intents(run_id, operation_key, project_id, environment, target_revision, source_sha, image_digest, desired_commit, workflow_run_id, status), verified_delivery_evidence(intent_id, observed_digest, rollout_json, smoke_json, captured_at), staging_evidence(staging_evidence_id, run_id, intent_id, policy_revision, smoke_ref, observation_ref, verdict, created_at), staging_samples(evidence_id, signal_id, event_id, observed_at, outcome). Unique operation_key and (evidence_id, signal_id, event_id). Keep immutable audit refs for superseded evidence.

## Migration and lifecycle

Create additive structures first. On rollback, disable writers and preserve evidence for export. Measure retention requirements before deletion. Workspace checks apply to every read and write.
