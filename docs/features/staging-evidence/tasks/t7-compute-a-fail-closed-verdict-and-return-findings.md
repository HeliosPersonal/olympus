---
id: "T7"
title: "Compute a fail-closed verdict and return findings"
layer: "domain"
deps: ["T4", "T5", "T6"]
blocks: ["T8"]
acs: ["AC-07"]
files_hint: ["lib/staging/verdict.js", "tests/staging-verdict.test.js"]
owner: "Olympus implementer"
estimate: "S"
context_budget: "M"
status: "todo"
step: ""
---

# T7 — Compute a fail-closed verdict and return findings

## Place in the sequence

- **Blocked by** T4 — Qualify rollout against the candidate digest, T5 — Capture synthetic learner smoke evidence, T6 — Collect a bounded staging observation window
- **Blocks** T8 — Expose the staging evidence projection
- **Wave** 5
- **Delivery role** domain · model tier **balanced** for implementation · independent **judgment** reviewer for the authorization and recovery invariant · local or fixture mode until explicitly authorized

## Why (user story)

> **As a** Owner
> **I want** to see an explicit verdict and the reasons that block it
> **So that** I can make a release decision from evidence

— `spec.md §4, US-04, verbatim` · [source](../spec.md)

This task delivers exact digest, smoke, completed observations and supersession.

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

### AC-07 — domain invariant

> **Given** rollout and smoke pass for the pinned digest
> **When** the observation window closes
> **Then** the verdict is ready only with complete healthy evidence; failures, missing coverage or superseded candidates append a linked finding and deny production handoff.

— `spec.md §5, AC-07, verbatim` · [source](../spec.md)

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

Pass the planned test for AC-07 in `tests/staging-verdict.test.js` and record verification output. Live credentials, production promotion or broad repository/cluster writes require an explicit grant.
