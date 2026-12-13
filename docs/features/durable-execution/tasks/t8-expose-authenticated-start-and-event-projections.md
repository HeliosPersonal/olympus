---
id: "T8"
title: "Expose authenticated start and event projections"
layer: "ports"
deps: ["T1", "T6", "T7"]
blocks: ["T9"]
acs: ["AC-01", "AC-08"]
files_hint: ["src/server/portal-api.js", "lib/execution/routes.js", "tests/execution-api.test.js"]
owner: "Olympus implementer"
estimate: "S"
context_budget: "M"
status: "todo"
step: ""
---

# T8 — Expose authenticated start and event projections

## Place in the sequence

- **Blocked by** T1 — Persist immutable run identity, T6 — Run the server scheduler and reconcile side effects, T7 — Persist findings, budgets and safe rework decisions
- **Blocks** T9 — Render the durable run and decision state
- **Wave** 4
- **Delivery role** ports · model tier **balanced** · local or fixture mode until explicitly authorized

## Why (user story)

> **As a** Observer
> **I want** to reopen a task and read its history as my role permits
> **So that** I can track work without changing it

— `spec.md §4, US-05, verbatim` · [source](../spec.md)

This task covers fresh branch resolution, pinned idempotent Start, project ownership, stale revisions and observer permissions.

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

### AC-01 — happy path

> **Given** an authorized backlog task at workflow revision R and a configured base ref that has moved since project discovery
> **When** start is received twice with the same idempotency key and a new workflow is saved after the first start
> **Then** both responses identify one run pinned to workflow revision R and the base SHA resolved at the first start, regardless of the older discovery SHA.

— `spec.md §5, AC-01, verbatim` · [source](../spec.md)

### AC-08 — authorization

> **Given** two project scopes and an observer
> **When** an authorized owner starts work and the browser closes
> **Then** the server continues and projects durable events to allowed readers; cross-project or observer mutations return an error.

— `spec.md §5, AC-08, verbatim` · [source](../spec.md)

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

Pass the planned API tests for AC-01 and AC-08 in `tests/execution-api.test.js` and record verification output. Live credentials, production promotion or broad repository/cluster writes require an explicit grant.
