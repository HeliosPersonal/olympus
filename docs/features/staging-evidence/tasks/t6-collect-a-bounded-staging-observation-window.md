---
id: "T6"
title: "Collect a bounded staging observation window"
layer: "infra"
deps: ["T1", "T2"]
blocks: ["T7"]
acs: ["AC-06"]
files_hint: ["lib/staging/observe.js", "tests/staging-observe.test.js"]
owner: "Olympus implementer"
estimate: "S"
context_budget: "M"
status: "todo"
step: ""
---

# T6 — Collect a bounded staging observation window

## Place in the sequence

- **Blocked by** T1 — Store a pinned staging delivery and immutable verdict, T2 — Validate the delivery correlation contract
- **Blocks** T7 — Compute a fail-closed verdict and return findings
- **Wave** 2
- **Delivery role** infra · model tier **balanced** · local or fixture mode until explicitly authorized

## Why (user story)

> **As a** Owner
> **I want** to see an explicit verdict and the reasons that block it
> **So that** I can make a release decision from evidence

— `spec.md §4, US-04, verbatim` · [source](../spec.md)

This task delivers timestamped deduped telemetry adapter and restart-safe window.

## Inlined context

> Pin candidate, requested desiredCommit, dispatch key and target revision. Authenticate the expected workflow; compare envelope project, environment, namespace, sourceSha, imageDigest, desiredCommit, workflowRunId, producerWorkflowRunId and targetRevision to the verified operation. Keep its redacted projection separate. Run the pinned project smoke profile against the verified digest and target generation. Compare authoritative generation at window start, during sampling and before committing the verdict; missing proof or takeover denies ready and appends a finding.

— `sad.md §6, runtime view, verbatim` · [source](../sad.md)

> Stage approval consumes an immutable candidate joined to CI workflow run, observed digest, target revision, smoke and observation evidence. Failed, missing or superseded evidence cannot become staging-ready.

— `ADR 0001 §Decision outcome, pilot baseline, verbatim` · [source](../adr/0001.md)

> Grant staging only to the least-privileged delivery and observer accounts. Store redacted evidence and references to controlled CI and OpenTelemetry sources, excluding bot tokens, database credentials and real learner identifiers. An agent never writes to the cluster directly.

— `spec.md §6.1, authorization and data limits, verbatim` · [source](../spec.md)



If the code disagrees with a referenced assumption, capture the discrepancy and revise the agreed plan. Do not silently widen scope.

## Data delta

> Proposed records: delivery_intents(intent_id, run_id, operation_key, project_id, environment, namespace, target_revision, source_sha, image_digest, desired_commit, workflow_run_id, status), verified_delivery_evidence(evidence_ref, intent_id, producer_workflow_run_id, observed_digest, target_generation, rollout_json, smoke_json, captured_at), staging_evidence(staging_evidence_id, run_id, intent_id, policy_revision, delivery_evidence_ref, target_generation, smoke_profile_id, smoke_profile_revision, smoke_ref, observation_ref, verdict, created_at), staging_samples(evidence_id, signal_id, event_id, observed_at, outcome, observed_digest, target_generation). Unique operation_key and (evidence_id, signal_id, event_id). Accept samples only with the verified candidate digest and target generation; mismatches and unavailable observation become findings. A ready verdict requires a delivery reference from the same intent and a matching target generation. Smoke evidence pins the profile ID and revision. Keep immutable audit refs for superseded evidence.

— `data-model.md §Entities, pilot records, verbatim` · [source](../data-model.md)

## API contract

No new public endpoint. Reuse the versioned task and evidence types.

## Acceptance criteria

### AC-06 — error

> **Given** a policy defines a time window and required signals for a pinned digest and target generation
> **When** collection resumes after restart, receives duplicates or observes a replacement during the window
> **Then** coverage counts only unique timestamped samples for the pinned digest and generation; missing coverage remains unknown, and takeover invalidates the window.

— `spec.md §5, AC-06, verbatim` · [source](../spec.md)

## Checklist

- Test an overlapping rollout for a different digest and a replacement at the same digest with a new generation; verify no replacement sample credits the original window.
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

Pass the planned test for AC-06 in `tests/staging-observe.test.js` and record verification output. Live credentials, production promotion or broad repository/cluster writes require an explicit grant.
