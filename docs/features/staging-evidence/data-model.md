# Data model — staging-evidence

## Entities

Proposed records: delivery_intents(intent_id, run_id, operation_key, project_id, environment, namespace, target_revision, source_sha, image_digest, desired_commit, workflow_run_id, status), verified_delivery_evidence(evidence_ref, intent_id, producer_workflow_run_id, observed_digest, target_generation, rollout_json, smoke_json, captured_at), staging_evidence(staging_evidence_id, run_id, intent_id, policy_revision, delivery_evidence_ref, target_generation, smoke_profile_id, smoke_profile_revision, smoke_ref, observation_ref, verdict, created_at), staging_samples(evidence_id, signal_id, event_id, observed_at, outcome, observed_digest, target_generation). Unique operation_key and (evidence_id, signal_id, event_id). Accept samples only with the verified candidate digest and target generation; mismatches and unavailable observation become findings. A ready verdict requires a delivery reference from the same intent and a matching target generation. Smoke evidence pins the profile ID and revision. Keep immutable audit refs for superseded evidence.

## Migration and lifecycle

Create additive structures first. On rollback, disable writers and preserve evidence for export. Measure retention requirements before deletion. Workspace checks apply to every read and write.
