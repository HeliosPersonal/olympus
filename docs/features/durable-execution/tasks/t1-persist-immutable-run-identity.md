---
id: "T1"
title: "Persist immutable run identity"
layer: "migration"
deps: []
blocks: ["T2", "T8"]
acs: ["AC-01"]
files_hint: ["docs/features/durable-execution/migrations/01_create_execution_records.up.sql", "docs/features/durable-execution/migrations/01_create_execution_records.down.sql", "lib/execution/store.js", "tests/execution-store.test.js"]
owner: "Olympus implementer"
estimate: "S"
context_budget: "M"
status: "todo"
step: ""
---

# T1 — Persist immutable run identity

## Place in the sequence

- **Blocked by** —
- **Blocks** T2 — Fence claims and recover expired attempts, T8 — Expose authenticated start and event projections
- **Wave** 1
- **Delivery role** migration · model tier **balanced** · local or fixture mode until explicitly authorized

## Why (user story)

> **As a** Owner
> **I want** to start a task once and keep its inputs fixed
> **So that** I can return to the same run and know what was authorized

— `spec.md §4, US-01, verbatim` · [source](../spec.md)

This task delivers run schema, pinned start settings and uniqueness.

## Inlined context

> Start validates actor, idempotency key and configuration revision. For a new key, resolve the configured base ref to a fresh baseSourceSha, independent of discoverySha. Snapshot it with task fields, workflowRevision, runtime bindings and targets. Replays return the original snapshot. A worker commits a claim and operation key before execution. Reconcile results after a restart. Missing evidence, exhausted budgets and unknown side effects block. Duplicate completions reuse the attempt correlation.

— `sad.md §6, runtime view, verbatim` · [source](../sad.md)

> Persist runs, leases, attempts and events in a separate SQLite execution schema. A server-owned worker reclaims expired leases and reconciles ambiguous side effects before replay. Both CLIs use one task/result contract and pass Git writes through a scoped action port.

— `ADR 0001 §Decision outcome, pilot baseline, verbatim` · [source](../adr/0001.md)

> Reuse Olympus authenticated roles. Derive authority from workspace and project, verify ownership on every API read and write, and use server-issued action grants for PR changes. Untrusted repository content and runner output remain data. No secrets in prompts, reports, state snapshots, argv or logs. Workspace permissions grant no cluster access.

— `spec.md §6.1, authorization and data limits, verbatim` · [source](../spec.md)



If the code disagrees with a referenced assumption, capture the discrepancy and revise the agreed plan. Do not silently widen scope.

## Data delta

Staged migration pair: [up SQL](../migrations/01_create_execution_records.up.sql), [down SQL](../migrations/01_create_execution_records.down.sql). Promote the pair verbatim into the next available Olympus migration slot. Validate apply and revert on empty and representative fixtures. Never run the down file against retained evidence.

> Proposed schema: runs(workspace_id, run_id, task_id, project_id, workflow_revision, config_json, source_sha, status, idempotency_key, actor_id, created_at), steps(run_id, step_id, status, ordinal), attempts(run_id, step_id, attempt_no, lease_id, lease_until, operation_key, checkpoint_ref, usage_json, outcome), run_events(run_id, seq, kind, recorded_at, payload_json), run_artifacts(run_id, ref, digest, media_type, recorded_at). Unique (workspace_id, idempotency_key), (run_id, step_id, attempt_no), (run_id, seq), and operation_key; lease selection indexed on status and deadline. Artifact refs are server-generated and project scoped.

— `data-model.md §Entities, pilot records, verbatim` · [source](../data-model.md)

## API contract

No new public endpoint. Reuse the versioned task and evidence types.

## Acceptance criteria

### AC-01 — happy path

> **Given** an authorized backlog task at workflow revision R and a configured base ref that has moved since project discovery
> **When** start is received twice with the same idempotency key and a new workflow is saved after the first start
> **Then** both responses identify one run pinned to workflow revision R and the base SHA resolved at the first start, regardless of the older discovery SHA.

— `spec.md §5, AC-01, verbatim` · [source](../spec.md)

## Checklist

- Keep writes within the listed modules, in a task worktree when using both clients.
- Add a failing storage test for duplicate scoped keys, snapshot retention and rollback. Receive a resolved source SHA from the caller fixture. The fresh ref lookup and HTTP start responses belong to [T8](t8-expose-authenticated-start-and-event-projections.md).
- Run the applicable build and tests. Mark any real GitHub, Kubernetes, identity or CLI check skipped when not configured.

## Edge cases

| Case | Expected behavior |
|---|---|
| Inputs stale, invalid or outside project scope | Return a blocked or hidden result with no external change |
| Existing operation or evidence discovered during retry | Reuse the correlation key and verify the winning result |
| Live prerequisites missing | Reproduce using the synthetic fixture and report the live readiness blocker |

## Definition of Done

Verify migration apply/revert and the storage slice of AC-01 in `tests/execution-store.test.js`: the scoped idempotency key retains a single immutable run snapshot. [T8](t8-expose-authenticated-start-and-event-projections.md) verifies fresh branch resolution and the duplicate Start responses. Record verification output. Live credentials, production promotion or broad repository/cluster writes require an explicit grant.
