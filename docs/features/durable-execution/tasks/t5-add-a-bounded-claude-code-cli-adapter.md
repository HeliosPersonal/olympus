---
id: "T5"
title: "Add a bounded Claude Code CLI adapter"
layer: "infra"
deps: ["T3"]
blocks: ["T10"]
acs: ["AC-05"]
files_hint: ["lib/execution/adapters/claude.js", "tests/claude-adapter.test.js"]
owner: "Olympus implementer"
estimate: "S"
context_budget: "M"
status: "todo"
step: ""
---

# T5 — Add a bounded Claude Code CLI adapter

## Place in the sequence

- **Blocked by** T3 — Normalize the first runner contract with a fake adapter
- **Blocks** T10 — Gate the pilot with shared fixture and restart tests
- **Wave** 2
- **Delivery role** infra · model tier **balanced** · local or fixture mode until explicitly authorized

## Why (user story)

> **As a** Worker operator
> **I want** to verify claims and normalize results across supported clients
> **So that** I can run the same task regardless of provider

— `spec.md §4, US-03, verbatim` · [source](../spec.md)

This task delivers local executable discovery, argv, cancellation and synthetic fixture.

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

### AC-05 — error

> **Given** a Claude Code adapter configured with a supported model
> **When** the same portable fixture executes
> **Then** the normalized result meets the same acceptance criteria, the worker cannot read sentinel ambient credentials, MCP config or files outside its task checkout, and unavailable capability or containment blocks before dispatch.

— `spec.md §5, AC-05, verbatim` · [source](../spec.md)

## Checklist

- Add a negative sentinel fixture outside the checkout for ambient configuration, credential environment variables and MCP discovery. Assert isolation fails closed before dispatch when unavailable. No real credentials are used.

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

Pass the planned test for AC-05 in `tests/claude-adapter.test.js` and record verification output. Live credentials, production promotion or broad repository/cluster writes require an explicit grant.
