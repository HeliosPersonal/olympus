# Data model — production-promotion

## Entities

| Entity | Keys and constraints | Lifecycle |
|---|---|---|
| approval_events | Event ID primary key; project_id and run_id foreign keys to run records. Actor derived from authenticated subject. Decision is approved or rejected. Immutable envelope carries staging_evidence_id, source_sha, image_digest, staging_target_revision, production_target_revision, promotion_id and event timestamps. | Append-only. A changed candidate requires a new promotion ID; mark old promotion superseded through a linked event. |
| production_dispatches | promotion_id unique; operation_key unique. References the approved decision and stores desired_commit, target revision, requested digest, external workflow_run_id when known, and outcome. | Reserve before dispatch in the same transaction as the decision where possible. If external result is uncertain, reconcile through the operation key. Do not retry the write before reconciliation. |
| production_claims | promotion_id unique. Stores operation_key, authenticated workflow subject, exact desired_commit, candidate and target revision; references the existing reserved production dispatch. | First claim atomically binds the operation before credential use. Replay succeeds only for the same caller and immutable operation. |
| production_observations | Observation ID; unique (promotion_id, event_id); stores redacted evidence refs, target, recorded run, digest, timestamps and status. | Keep historical evidence append-only. A revised verdict creates a new event linked to earlier evidence. |
| findings | Unique (run_id, fingerprint) for production observation findings. | Link to task and originating observation. Duplicate signals reuse the finding. |

The staging and production target revisions are opaque non-empty text values. Preserve each exact value across the owner decision, CI claim and reconciliation.

## Migration and lifecycle

Use an additive approval and dispatch migration with an empty default for existing runs. Before live use, test rollback on a private fixture database; once records exist, preserve exportable audit history rather than silently dropping it in a rollback. A rollout read failure remains inconclusive. The prior staged run and approval remain independently attributable.
