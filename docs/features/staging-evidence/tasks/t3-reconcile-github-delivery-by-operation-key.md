---
id: "T3"
title: "Reconcile GitHub delivery by operation key"
layer: "infra"
deps: ["T1", "T2"]
blocks: ["T4"]
acs: ["AC-03"]
files_hint: ["lib/staging/delivery.js", "tests/staging-delivery.test.js"]
owner: "Olympus implementer"
estimate: "S"
context_budget: "M"
status: "todo"
step: ""
---

# T3 — Reconcile GitHub delivery by operation key

## Place in the sequence

- **Blocked by** T1 — Store a pinned staging delivery and immutable verdict, T2 — Validate the delivery correlation contract
- **Blocks** T4 — Qualify rollout against the candidate digest
- **Wave** 2
- **Delivery role** infra · model tier **balanced** for implementation · independent **judgment** reviewer for the authorization and recovery invariant · local or fixture mode until explicitly authorized

## Why (user story)

> **As a** Release operator
> **I want** to recover after duplicate or lost CI signals
> **So that** I can avoid starting a second delivery

— `spec.md §4, US-02, verbatim` · [source](../spec.md)

This task delivers authorized Actions dispatch seam and authenticated outcome lookup.

## Inlined context

> Pin candidate and target revision. Record dispatch key and requested desiredCommit. Compare DeliveryEvidence to projectId, environment, desiredCommit, workflowRunId and imageDigest. A wrong digest blocks. Run synthetic smoke for that same deployment, then pin observation start/end and samples. On missing/negative evidence keep the task blocked and append a structured finding.

— `sad.md §6, runtime view, verbatim` · [source](../sad.md)

> Stage approval consumes an immutable candidate joined to CI workflow run, observed digest, target revision, smoke and observation evidence. Failed, missing or superseded evidence cannot become staging-ready.

— `ADR 0001 §Decision outcome, pilot baseline, verbatim` · [source](../adr/0001.md)

> Grant staging only to the least-privileged delivery and observer accounts. Store redacted evidence and references to controlled CI and OpenTelemetry sources, excluding bot tokens, database credentials and real learner identifiers. An agent never writes to the cluster directly.

— `spec.md §6.1, authorization and data limits, verbatim` · [source](../spec.md)



If the code disagrees with a referenced assumption, capture the discrepancy and revise the agreed plan. Do not silently widen scope.

## Data delta

> Proposed records: delivery_intents(run_id, operation_key, project_id, environment, target_revision, source_sha, image_digest, desired_commit, workflow_run_id, status), verified_delivery_evidence(intent_id, observed_digest, rollout_json, smoke_json, captured_at), staging_evidence(staging_evidence_id, run_id, intent_id, policy_revision, smoke_ref, observation_ref, verdict, created_at), staging_samples(evidence_id, signal_id, event_id, observed_at, outcome). Unique operation_key and (evidence_id, signal_id, event_id). Keep immutable audit refs for superseded evidence.

— `data-model.md §Entities, pilot records, verbatim` · [source](../data-model.md)

## API contract

No new public endpoint. Reuse the versioned task and evidence types.

## Acceptance criteria

### AC-03 — cross-context

> **Given** a dispatch event is replayed or its response is lost
> **When** Olympus reconciles the recorded operation
> **Then** it reuses the known workflow run and does not assume completion from a callback alone.

— `spec.md §5, AC-03, verbatim` · [source](../spec.md)

## Checklist

- Keep writes within the listed modules, in a task worktree when using both clients.
- Add a failing acceptance check based on the quoted scenario, implement the smallest change and rerun it.
- Run the applicable build and tests. Mark any real GitHub, Kubernetes, identity or CLI check skipped when not configured.

An independent reviewer checks this change before enabling its authorization or recovery behavior for live workloads.

## Edge cases

| Case | Expected behavior |
|---|---|
| Inputs stale, invalid or outside project scope | Return a blocked or hidden result with no external change |
| Existing operation or evidence discovered during retry | Reuse the correlation key and verify the winning result |
| Live prerequisites missing | Reproduce using the synthetic fixture and report the live readiness blocker |

## Definition of Done

Pass the planned test for AC-03 in `tests/staging-delivery.test.js` and record verification output. Live credentials, production promotion or broad repository/cluster writes require an explicit grant.
