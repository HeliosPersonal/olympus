---
id: "T5"
title: "Create one linked backlog item"
layer: "app"
deps: ["T4"]
blocks: ["T6"]
acs: ["AC-05"]
files_hint: ["incident-triage/link-task.js", "test/incident-link-task.test.js"]
owner: "Balanced implementer with independent judgment review"
estimate: "S"
context_budget: "S"
status: "todo"
step: ""
---

# T5 — Create one linked backlog item

## Place in the sequence

Wave 4. Requires T4 (Corroborate version and evidence freshness). Blocks T6 (Expose guarded incident actions).

## Why (user story)

### US-05: Link a verified incident to the backlog

**As a** Owner
**I want** to create a follow-up issue from verified evidence
**So that** there is one durable action with a clear source

spec.md §4, US-05, verbatim — [story](../spec.md#us-05-link-a-verified-incident-to-the-backlog).

## Inlined context

Use server backlog creation with a stable sourceRef in the same commit as the incident link and audit event. Enforce current owner and verified state; retries resolve the existing link.

Verify signal provenance and deduplicate by stable project-scoped identity. Work against synthetic inputs and isolate provider effects. Keep workspace scope and sanitized evidence. Resolve a contradiction against the sources before building.

sad.md §§5–6, T5, abridged — [SAD §§5–6](../sad.md#5-building-block-view) · [ADR 0001](../adr/0001-verify-signal-provenance-and-deduplicate-by-stable-project-scoped-identity.md).

## Data delta

See `operational_signal_receipts`, `operational_incidents` in the [data model](../data-model.md#entities) for field and key definitions applicable to this operation.

data-model.md §Entities, active operation, abridged.

Write the incident-task link and backlog item in one transaction, using the stable incident ID.

sad.md §5, T5, abridged — [building blocks](../sad.md#5-building-block-view).

## API contract

Internal — no API surface owned by this card. Preserve the documented provider and service boundaries.

sad.md §5, T5, abridged — [interface](../sad.md#5-building-block-view).

## Acceptance criteria

### AC-05 (US-05) — domain invariant

**Given** the owner reviews an eligible verified incident and repeats a request to create a backlog item
**When** Olympus processes the repeated request
**Then** one task exists with the incident and evidence reference and cannot trigger deployment automatically

spec.md §5, AC-05, verbatim — [criterion](../spec.md#5-acceptance-criteria).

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

sad.md §6, T5, abridged — [runtime](../sad.md#6-runtime-view).

## Definition of Done

The named integration check “create one task across repeated owner actions” passes and the task records build and relevant suite output.

[Named test and fixture guidance](../test-plan.md#ac-coverage). Report skipped live verification explicitly. Execute only authorized changes within the listed task paths.
