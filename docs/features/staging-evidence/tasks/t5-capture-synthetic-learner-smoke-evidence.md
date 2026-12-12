---
id: "T5"
title: "Capture synthetic learner smoke evidence"
layer: "app"
deps: ["T2", "T4"]
blocks: ["T7"]
acs: ["AC-05"]
files_hint: ["lib/staging/smoke.js", "tests/staging-smoke.test.js"]
owner: "Olympus implementer"
estimate: "S"
context_budget: "M"
status: "todo"
step: ""
---

# T5 — Capture synthetic learner smoke evidence

## Place in the sequence

- **Blocked by** T2 — Validate the delivery correlation contract, T4 — Qualify rollout against the candidate digest
- **Blocks** T7 — Compute a fail-closed verdict and return findings
- **Wave** 4
- **Delivery role** app · model tier **balanced** · local or fixture mode until explicitly authorized

## Why (user story)

> **As a** QA operator
> **I want** to review assertions from an isolated testing identity
> **So that** I can trust that evidence belongs to the pinned rollout

— `spec.md §4, US-03, verbatim` · [source](../spec.md)

This task delivers staging fixture start lesson, answer card, verify persisted progress.

## Inlined context

> Pin candidate, requested desiredCommit, dispatch key and target revision. Authenticate the expected workflow; compare envelope project, environment, namespace, sourceSha, imageDigest, desiredCommit, workflowRunId, producerWorkflowRunId and targetRevision to the verified operation. Keep its redacted projection separate. Run the pinned project smoke profile against the verified digest and target generation. Compare authoritative generation at window start, during sampling and before committing the verdict; missing proof or takeover denies ready and appends a finding.

— `sad.md §6, runtime view, verbatim` · [source](../sad.md)

> Stage approval consumes an immutable candidate joined to CI workflow run, observed digest, target revision, smoke and observation evidence. Failed, missing or superseded evidence cannot become staging-ready.

— `ADR 0001 §Decision outcome, pilot baseline, verbatim` · [source](../adr/0001.md)

> Grant staging only to the least-privileged delivery and observer accounts. Store redacted evidence and references to controlled CI and OpenTelemetry sources, excluding bot tokens, database credentials and real learner identifiers. An agent never writes to the cluster directly.

— `spec.md §6.1, authorization and data limits, verbatim` · [source](../spec.md)



If the code disagrees with a referenced assumption, capture the discrepancy and revise the agreed plan. Do not silently widen scope.

## Data delta

No DB changes. Use reads and writes from the execution service as scoped to this task.

## API contract

> Authenticated DeliveryEvidenceIntake joins producer, desired revision, source digest, target revision and rollout workflow. Verified rollout also requires observed digest and authoritative target generation. GET /api/runs/{runId}/staging-evidence projects scoped redacted evidence and findings, including the references to matching smoke-profile and observation evidence. Only current ready proof may be used for promotion.

— `contracts/interface.md §Version 1 interface, boundary slice, verbatim` · [source](../contracts/interface.md)

## Acceptance criteria

### AC-05 — happy path

> **Given** a versioned project smoke profile, isolated test identity and matching deployment
> **When** the synthetic fixture executes the configured scenario
> **Then** profile, digest, generation and per-step assertions are retained through a redacted reference; missing or changed bindings block the smoke result.

— `spec.md §5, AC-05, verbatim` · [source](../spec.md)

## Checklist

- Execute only the versioned profile allowlisted for this project and target. Demonstrate Constant Learning learner assertions and an approved starter fixture. Reject an unknown profile or changed digest/generation.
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

Pass the planned test for AC-05 in `tests/staging-smoke.test.js` and record verification output. Live credentials, production promotion or broad repository/cluster writes require an explicit grant.
