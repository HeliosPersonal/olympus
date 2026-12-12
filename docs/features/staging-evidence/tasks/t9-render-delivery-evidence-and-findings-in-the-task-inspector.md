---
id: "T9"
title: "Render delivery evidence and findings in the task inspector"
layer: "ui"
deps: ["T8"]
blocks: ["T10"]
acs: ["AC-09"]
files_hint: ["src.jsx", "panels.jsx", "style.css", "tests/staging-evidence.spec.js"]
owner: "Olympus implementer"
estimate: "S"
context_budget: "M"
status: "todo"
step: ""
---

# T9 — Render delivery evidence and findings in the task inspector

## Place in the sequence

- **Blocked by** T8 — Expose the staging evidence projection
- **Blocks** T10 — Verify end-to-end staging with mock and explicit live gates
- **Wave** 7
- **Delivery role** ui · model tier **balanced** · local or fixture mode until explicitly authorized

## Why (user story)

> **As a** Observer
> **I want** to open redacted verification reports within my project
> **So that** I can understand the outcome without seeing secrets

— `spec.md §4, US-05, verbatim` · [source](../spec.md)

This task delivers reuse run card, audit entries, status tags and evidence links.

## Inlined context

> Pin candidate and target revision. Record dispatch key and requested desiredCommit. Compare DeliveryEvidence to projectId, environment, desiredCommit, workflowRunId and imageDigest. A wrong digest blocks. Run synthetic smoke for that same deployment, then pin observation start/end and samples. On missing/negative evidence keep the task blocked and append a structured finding.

— `sad.md §6, runtime view, verbatim` · [source](../sad.md)

> Stage approval consumes an immutable candidate joined to CI workflow run, observed digest, target revision, smoke and observation evidence. Failed, missing or superseded evidence cannot become staging-ready.

— `ADR 0001 §Decision outcome, pilot baseline, verbatim` · [source](../adr/0001.md)

> Grant staging only to the least-privileged delivery and observer accounts. Store redacted evidence and references to controlled CI and OpenTelemetry sources, excluding bot tokens, database credentials and real learner identifiers. An agent never writes to the cluster directly.

— `spec.md §6.1, authorization and data limits, verbatim` · [source](../spec.md)

> Reuse run inspector, Environments release list, status tag, metric rows and audit link. Show intent pending, rollout mismatch, smoke failure, observation in progress/inconclusive, ready and superseded. Display digest and evidence timestamp alongside each observation.

— `screens.md SCR-01, run inspector, verbatim` · [source](../screens.md)

If the code disagrees with a referenced assumption, capture the discrepancy and revise the agreed plan. Do not silently widen scope.

## Data delta

No DB changes. Use reads and writes from the execution service as scoped to this task.

## API contract

> ReleaseTarget {projectId, environment, namespace, sourceSha, imageDigest}; DeliveryEvidence {projectId, environment, desiredCommit, workflowRunId, observedDigest?, rollout, smoke}; rollout.status is verified, failed or unknown. Verified rollout requires a matching SHA-256 digest; failed or unknown rollout may omit it or report null. CI smoke is workload readiness; the Olympus learner journey has its own smokeRef. Olympus wraps these with taskId, runId, targetRevision and policyRevision. StagingEvidence {stagingEvidenceId, runId, taskId, projectId, releaseTarget, targetRevision, desiredCommit, workflowRunId, deliveryEvidenceRef, smokeRef, observationRef, verdict, createdAt}. Verdict enum pending|ready|blocked|inconclusive. Deploy runner inputs are server-authored. GET /api/runs/{runId}/staging-evidence returns permitted evidence and findings only. Production promotion may consume ready proof only.

— `contracts/interface.md §Version 1 interface, boundary slice, verbatim` · [source](../contracts/interface.md)

## Acceptance criteria

### AC-09 — happy path

> **Given** a verified, blocked or inconclusive staging run
> **When** the owner opens its task
> **Then** the view shows digest, target, workflow run, rollout, smoke, window, cost and reasons with redacted drill-down links.

— `spec.md §5, AC-09, verbatim` · [source](../spec.md)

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

Pass the planned test for AC-09 in `tests/staging-evidence.spec.js` and record verification output. Live credentials, production promotion or broad repository/cluster writes require an explicit grant.
