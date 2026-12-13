---
id: "T6"
title: "Expose guarded incident actions"
layer: "wiring"
deps: ["T5"]
blocks: ["T7"]
acs: ["AC-06"]
files_hint: ["src/server/portal-api.js", "test/incident-link-http.test.js"]
owner: "Balanced implementer"
estimate: "S"
context_budget: "S"
status: "todo"
step: ""
---

# T6 — Expose guarded incident actions

## Place in the sequence

Wave 5. Requires T5 (Create one linked backlog item). Blocks T7 (Build the real incident review states).

## Why (user story)

### US-06: Keep incident write actions role-scoped

**As a** Observer
**I want** to inspect incident findings without changing the backlog
**So that** operators can safely share a read view

spec.md §4, US-06, verbatim — [story](../spec.md#us-06-keep-incident-write-actions-role-scoped).

## Inlined context

Reuse workspace role guard before opening the transaction. Do not accept client supplied task or evidence templates as authoritative. Expose sanitized responses only.

Verify signal provenance and deduplicate by stable project-scoped identity. Work against synthetic inputs and isolate provider effects. Keep workspace scope and sanitized evidence. Resolve a contradiction against the sources before building.

sad.md §§5–6, T6, abridged — [SAD §§5–6](../sad.md#5-building-block-view) · [ADR 0001](../adr/0001-verify-signal-provenance-and-deduplicate-by-stable-project-scoped-identity.md).

## Data delta

Verify workspace/scoped incident membership and owner permission at the API boundary.

sad.md §5, T6, abridged — [building blocks](../sad.md#5-building-block-view).

## API contract

Resolve request and response types against [OpenAPI](../contracts/openapi.yaml).

contracts/openapi.yaml paths, active operation, abridged.

POST /api/operations/signals accepts authenticated sourceId, eventId, typed observable, occurredAt, projectId, environment and optional observedDigest. GET /api/projects/:projectId/incidents lists incident summaries with environment/status filters. POST /api/projects/:projectId/incidents/:id/link-task confirms the evidence-backed issue in the current revision. 403 denies unauthorized source/role, 409 reports conflicting event reuse or stale state, 422 reports invalid/unbound targets.

sad.md §5, T6, abridged — [interface](../sad.md#5-building-block-view).

## Acceptance criteria

### AC-06 (US-06) — authorization

**Given** an observer opens a verified incident and attempts to create a follow-up
**When** Olympus checks the action
**Then** the observer can still read permitted evidence but cannot create or change the linked item

spec.md §5, AC-06, verbatim — [criterion](../spec.md#5-acceptance-criteria).

## Checklist

- [ ] Read the live repository and confirm the indicated insertion points.
- [ ] Add the named failure or acceptance test first.
- [ ] Implement the smallest bounded change. Reuse existing roles, data and UI primitives.
- [ ] Run the build and relevant suite and capture actual output.

## Edge cases

| Case | Expected behavior |
|---|---|
| Evidence is insufficient or provider is unavailable | Preserve confirmed state and surface a scoped blocked/retryable result. |
| Work is retried or concurrent | Treat already-completed effects as idempotent and avoid any duplicate transition. |

sad.md §6, T6, abridged — [runtime](../sad.md#6-runtime-view).

## Definition of Done

The named integration check “refuse observer issue linking” passes and the task records build and relevant suite output.

[Named test and fixture guidance](../test-plan.md#ac-coverage). Report skipped live verification explicitly. Execute only authorized changes within the listed task paths.
