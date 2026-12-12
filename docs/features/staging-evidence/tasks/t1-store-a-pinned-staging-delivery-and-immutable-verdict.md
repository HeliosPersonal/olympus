---
id: "T1"
title: "Store a pinned staging delivery and immutable verdict"
layer: "migration"
deps: []
blocks: ["T3", "T6"]
acs: ["AC-01"]
files_hint: ["docs/features/staging-evidence/migrations/01_create_staging_evidence.up.sql", "docs/features/staging-evidence/migrations/01_create_staging_evidence.down.sql", "lib/staging/store.js", "tests/staging-store.test.js"]
owner: "Olympus implementer"
estimate: "S"
context_budget: "M"
status: "todo"
step: ""
---

# T1 — Store a pinned staging delivery and immutable verdict

## Place in the sequence

- **Blocked by** —
- **Blocks** T3 — Reconcile GitHub delivery by operation key, T6 — Collect a bounded staging observation window
- **Wave** 1
- **Delivery role** migration · model tier **balanced** · local or fixture mode until explicitly authorized

## Why (user story)

> **As a** Owner
> **I want** to tie a task to one verified target and artifact
> **So that** I can tell which change was tested

— `spec.md §4, US-01, verbatim` · [source](../spec.md)

This task delivers intent, evidence and event uniqueness.

## Inlined context

> Pin candidate and target revision. Record dispatch key and requested desiredCommit. Compare DeliveryEvidence to projectId, environment, desiredCommit, workflowRunId and imageDigest. A wrong digest blocks. Run synthetic smoke for that same deployment, then pin observation start/end and samples. On missing/negative evidence keep the task blocked and append a structured finding.

— `sad.md §6, runtime view, verbatim` · [source](../sad.md)

> Stage approval consumes an immutable candidate joined to CI workflow run, observed digest, target revision, smoke and observation evidence. Failed, missing or superseded evidence cannot become staging-ready.

— `ADR 0001 §Decision outcome, pilot baseline, verbatim` · [source](../adr/0001.md)

> Grant staging only to the least-privileged delivery and observer accounts. Store redacted evidence and references to controlled CI and OpenTelemetry sources, excluding bot tokens, database credentials and real learner identifiers. An agent never writes to the cluster directly.

— `spec.md §6.1, authorization and data limits, verbatim` · [source](../spec.md)



If the code disagrees with a referenced assumption, capture the discrepancy and revise the agreed plan. Do not silently widen scope.

## Data delta

Staged migration pair: [up SQL](../migrations/01_create_staging_evidence.up.sql), [down SQL](../migrations/01_create_staging_evidence.down.sql). Promote the pair verbatim into the next available Olympus migration slot. Validate apply and revert on empty and representative fixtures. Never run the down file against retained evidence.

> Proposed records: delivery_intents(intent_id, run_id, operation_key, project_id, environment, namespace, target_revision, source_sha, image_digest, desired_commit, workflow_run_id, status), verified_delivery_evidence(evidence_ref, intent_id, producer_workflow_run_id, observed_digest, target_generation, rollout_json, smoke_json, captured_at), staging_evidence(staging_evidence_id, run_id, intent_id, policy_revision, delivery_evidence_ref, target_generation, smoke_profile_id, smoke_profile_revision, smoke_ref, observation_ref, verdict, created_at), staging_samples(evidence_id, signal_id, event_id, observed_at, outcome, observed_digest, target_generation). Unique operation_key and (evidence_id, signal_id, event_id). Accept samples only with the verified candidate digest and target generation; mismatches and unavailable observation become findings. A ready verdict requires a delivery reference from the same intent and a matching target generation. Smoke evidence pins the profile ID and revision. Keep immutable audit refs for superseded evidence.

— `data-model.md §Entities, pilot records, verbatim` · [source](../data-model.md)

## API contract

No new public endpoint. Reuse the versioned task and evidence types.

## Acceptance criteria

### AC-01 — happy path

> **Given** an eligible run and target snapshot
> **When** the staging intent is recorded twice for the same operation key
> **Then** it references one candidate and retains the original target revision, source SHA and digest.

— `spec.md §5, AC-01, verbatim` · [source](../spec.md)

## Checklist

- Keep writes within the listed modules, in a task worktree when using both clients.
- Add a failing acceptance check based on the quoted scenario, implement the smallest change and rerun it.
- Run the applicable build and tests. Mark any real GitHub, Kubernetes, identity or CLI check skipped when not configured.

## Edge cases

| Case | Expected behavior |
|---|---|
| Inputs stale, invalid or outside project scope | Return a blocked or hidden result with no external change |
| Existing operation or evidence discovered during retry | Reuse the correlation key and verify the winning result |
| Live prerequisites missing | Reproduce using the synthetic fixture and report the live readiness blocker |

## Definition of Done

Verify migration apply/revert and the planned test for AC-01 in `tests/staging-store.test.js`. Record verification output. Live credentials, production promotion or broad repository/cluster writes require an explicit grant.
