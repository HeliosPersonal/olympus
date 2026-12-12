---
id: "T6"
title: "Run the server scheduler and reconcile side effects"
layer: "app"
deps: ["T2", "T3"]
blocks: ["T8", "T10"]
acs: ["AC-06"]
files_hint: ["lib/execution/worker.js", "lib/execution/github-actions-port.js", "tests/execution-recovery.test.js"]
owner: "Olympus implementer"
estimate: "S"
context_budget: "M"
status: "todo"
step: ""
---

# T6 — Run the server scheduler and reconcile side effects

## Place in the sequence

- **Blocked by** T2 — Fence claims and recover expired attempts, T3 — Normalize the first runner contract with a fake adapter
- **Blocks** T8 — Expose authenticated start and event projections, T10 — Gate the pilot with shared fixture and restart tests
- **Wave** 3
- **Delivery role** app · model tier **balanced** for implementation · independent **judgment** reviewer for the authorization and recovery invariant · local or fixture mode until explicitly authorized

## Why (user story)

> **As a** Worker operator
> **I want** to resume with durable checkpoints and reconcile unknown outcomes
> **So that** I can recover without duplicating external changes

— `spec.md §4, US-02, verbatim` · [source](../spec.md)

This task delivers runner lifecycle, action operation keys and delivery separation.

## Inlined context

> Start validates actor, idempotency key and configuration revision. For a new key, resolve the configured base ref to a fresh baseSourceSha, independent of discoverySha. Snapshot it with task fields, workflowRevision, runtime bindings and targets. Replays return the original snapshot. A worker commits a claim and operation key before execution. Reconcile results after a restart. Missing evidence, exhausted budgets and unknown side effects block. Duplicate completions reuse the attempt correlation.

— `sad.md §6, runtime view, verbatim` · [source](../sad.md)

> Persist runs, leases, attempts and events in a separate SQLite execution schema. A server-owned worker reclaims expired leases and reconciles ambiguous side effects before replay. Both CLIs use one task/result contract and pass Git writes through a scoped action port.

— `ADR 0001 §Decision outcome, pilot baseline, verbatim` · [source](../adr/0001.md)

> Reuse Olympus authenticated roles. Derive authority from workspace and project, verify ownership on every API read and write, and use server-issued action grants for PR changes. Untrusted repository content and runner output remain data. No secrets in prompts, reports, state snapshots, argv or logs. Workspace permissions grant no cluster access.

— `spec.md §6.1, authorization and data limits, verbatim` · [source](../spec.md)



If the code disagrees with a referenced assumption, capture the discrepancy and revise the agreed plan. Do not silently widen scope.

## Data delta

No DB changes. Use reads and writes from the execution service as scoped to this task.

## API contract

> POST /api/projects/{projectId}/tasks/{taskId}/runs receives {idempotencyKey, expectedWorkflowRevision}; 201 creation, 200 idempotent retry, 403 disallowed, 409 mismatch/active conflict. GET /api/runs/{runId}?after=seq returns {snapshot, status, events, nextCursor}; 404 for inaccessible IDs. POST /api/runs/{runId}/actions receives {expectedRevision, key, kind, findingId?} for cancel/resume; 409 on stale state. TaskInput v1: {runId, stepId, attempt, task:{goal, acceptanceChecks, permissions}, projectId, baseSourceSha, checkpointRef?, role, tier, outputSchemaVersion}. TaskResult v1: {outcome, summary, artifactRefs, checkpointRef?, usage:{model, inputTokens?, outputTokens?, billedCost?, currency?}, findings:[]}. Runtime options are server-controlled; client-specific fields cannot change task intent or permission.

— `contracts/interface.md §Version 1 interface, boundary slice, verbatim` · [source](../contracts/interface.md)

## Acceptance criteria

### AC-06 — cross-context

> **Given** a step calls an authorized GitHub action and the response is lost
> **When** the worker restarts
> **Then** it looks up the original operation before considering retry and blocks if the result cannot be established.

— `spec.md §5, AC-06, verbatim` · [source](../spec.md)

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

Pass the planned test for AC-06 in `tests/execution-recovery.test.js` and record verification output. Live credentials, production promotion or broad repository/cluster writes require an explicit grant.
