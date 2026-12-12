---
id: "T8"
title: "Exercise an authorized dry run end to end"
layer: "tests"
deps: ["T7"]
blocks: ["T9"]
acs: ["AC-08"]
files_hint: ["tests/project-provisioning.spec.js", "test/fixtures/project-provisioning/"]
owner: "Balanced test author"
estimate: "S"
context_budget: "S"
status: "todo"
step: ""
---

# T8 — Exercise an authorized dry run end to end

## Place in the sequence

Wave 7. Requires T7 (Show preview and resumable progress). Blocks T9 (Hand off the first approved staging rollout).

## Why (user story)

### US-08: Avoid accidental live actions during pilot setup

**As a** Owner
**I want** to test provisioning against local fixtures
**So that** I can tell which claims still require a live check

spec.md §4, US-08, verbatim — [story](../spec.md#us-08-avoid-accidental-live-actions-during-pilot-setup).

## Inlined context

Add a selected environment fixture, stale fingerprint, late timeout and concurrent retry cases. Confirm external write is explicitly disabled except in configured execution adapters.

Use confirmed plans with durable idempotent steps. Work against synthetic inputs and isolate provider effects. Keep workspace scope and sanitized evidence. Resolve a contradiction against the sources before building.

sad.md §§5–6, T8, abridged — [SAD §§5–6](../sad.md#5-building-block-view) · [ADR 0001](../adr/0001-use-confirmed-plans-with-durable-idempotent-steps.md).

## Data delta

Use ephemeral data with fake provider identities and per-test isolation.

sad.md §5, T8, abridged — [building blocks](../sad.md#5-building-block-view).

## API contract

Internal — no API surface owned by this card. Preserve the documented provider and service boundaries.

sad.md §5, T8, abridged — [interface](../sad.md#5-building-block-view).

## Acceptance criteria

### AC-08 (US-08) — error

**Given** the live provider bindings are unavailable
**When** the owner exercises the same flow with synthetic provider responses
**Then** Olympus identifies simulation and records useful evidence without claiming live project creation

spec.md §5, AC-08, verbatim — [criterion](../spec.md#5-acceptance-criteria).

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

sad.md §6, T8, abridged — [runtime](../sad.md#6-runtime-view).

## Definition of Done

The named e2e-through-UI check “separate dry run from live creation” passes and the task records build and relevant suite output.

[Named test and fixture guidance](../test-plan.md#ac-coverage). Report skipped live verification explicitly. Execute only authorized changes within the listed task paths.
