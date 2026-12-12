---
id: "T2"
title: "Fence claims and recover expired attempts"
layer: "infra"
deps: ["T1"]
blocks: ["T6", "T7"]
acs: ["AC-02"]
files_hint: ["lib/execution/leases.js", "tests/execution-leases.test.js"]
owner: "Olympus implementer"
estimate: "S"
context_budget: "M"
status: "todo"
step: ""
---

# T2 — Fence claims and recover expired attempts

## Place in the sequence

- **Blocked by** T1 — Persist immutable run identity
- **Blocks** T6 — Run the server scheduler and reconcile side effects, T7 — Persist findings, budgets and safe rework decisions
- **Wave** 2
- **Delivery role** infra · model tier **balanced** · local or fixture mode until explicitly authorized

## Why (user story)

> **As a** Worker operator
> **I want** to resume with durable checkpoints and reconcile unknown outcomes
> **So that** I can recover without duplicating external changes

— `spec.md §4, US-02, verbatim` · [source](../spec.md)

This task delivers lease token, interval, fake clock and transaction recovery.

## Inlined context

> Start validates actor, idempotency key and configuration revision. For a new key, resolve the configured base ref to a fresh baseSourceSha, independent of discoverySha. Snapshot it with task fields, workflowRevision, runtime bindings and targets. Replays return the original snapshot. A worker commits a claim and operation key before execution. Reconcile results after a restart. Missing evidence, exhausted budgets and unknown side effects block. Duplicate completions reuse the attempt correlation.

— `sad.md §6, runtime view, verbatim` · [source](../sad.md)

> Persist runs, leases, attempts and events in a separate SQLite execution schema. A server-owned worker reclaims expired leases and reconciles ambiguous side effects before replay. Both CLIs use one task/result contract and pass Git writes through a scoped action port.

— `ADR 0001 §Decision outcome, pilot baseline, verbatim` · [source](../adr/0001.md)

> Reuse Olympus authenticated roles. Derive authority from workspace and project, verify ownership on every API read and write, and use server-issued action grants for PR changes. Untrusted repository content and runner output remain data. No secrets in prompts, reports, state snapshots, argv or logs. Workspace permissions grant no cluster access.

— `spec.md §6.1, authorization and data limits, verbatim` · [source](../spec.md)



If the code disagrees with a referenced assumption, capture the discrepancy and revise the agreed plan. Do not silently widen scope.

## Data delta

> Proposed schema: runs(workspace_id, run_id, task_id, project_id, workflow_revision, config_json, source_sha, status, idempotency_key, actor_id, created_at), steps(run_id, step_id, status, ordinal), attempts(run_id, step_id, attempt_no, lease_id, lease_until, operation_key, checkpoint_ref, usage_json, outcome), run_events(run_id, seq, kind, recorded_at, payload_json), run_artifacts(run_id, ref, digest, media_type, recorded_at). Unique (workspace_id, idempotency_key), (run_id, step_id, attempt_no), (run_id, seq), and operation_key; lease selection indexed on status and deadline. Artifact refs are server-generated and project scoped.

— `data-model.md §Entities, pilot records, verbatim` · [source](../data-model.md)

## API contract

No new public endpoint. Reuse the versioned task and evidence types.

## Acceptance criteria

### AC-02 — domain invariant

> **Given** a worker owns an attempt and exits after saving a checkpoint
> **When** a second worker reclaims its expired lease
> **Then** it resumes from the checkpoint and a completion from the old lease cannot mutate the run.

— `spec.md §5, AC-02, verbatim` · [source](../spec.md)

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

Pass the planned test for AC-02 in `tests/execution-leases.test.js` and record verification output. Live credentials, production promotion or broad repository/cluster writes require an explicit grant.
