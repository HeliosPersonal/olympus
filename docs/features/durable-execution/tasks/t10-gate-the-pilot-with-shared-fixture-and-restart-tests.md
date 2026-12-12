---
id: "T10"
title: "Gate the pilot with shared fixture and restart tests"
layer: "tests"
deps: ["T4", "T5", "T6", "T7", "T9"]
blocks: []
acs: ["AC-10"]
files_hint: ["tests/fixtures/execution/", "tests/execution-pilot.spec.js", "package.json"]
owner: "Olympus implementer"
estimate: "S"
context_budget: "M"
status: "todo"
step: ""
---

# T10 — Gate the pilot with shared fixture and restart tests

## Place in the sequence

- **Blocked by** T4 — Add a bounded Codex CLI adapter, T5 — Add a bounded Claude Code CLI adapter, T6 — Run the server scheduler and reconcile side effects, T7 — Persist findings, budgets and safe rework decisions, T9 — Render the durable run and decision state
- **Blocks** —
- **Wave** 6
- **Delivery role** tests · model tier **balanced** · local or fixture mode until explicitly authorized

## Why (user story)

> **As a** Worker operator
> **I want** to verify claims and normalize results across supported clients
> **So that** I can run the same task regardless of provider

— `spec.md §4, US-03, verbatim` · [source](../spec.md)

This task delivers client parity, model routing evidence and approval-before-live fixture.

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

No new public endpoint. Reuse the versioned task and evidence types.

## Acceptance criteria

### AC-10 — cross-context

> **Given** the same synthetic assignment and acceptance checks for both clients
> **When** the pilot gate runs
> **Then** it records available models and result evidence, and a live execution profile stays disabled if contract, budget, recovery or access checks fail.

— `spec.md §5, AC-10, verbatim` · [source](../spec.md)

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

Pass the planned test for AC-10 in `tests/execution-pilot.spec.js` and record verification output. Live credentials, production promotion or broad repository/cluster writes require an explicit grant.
