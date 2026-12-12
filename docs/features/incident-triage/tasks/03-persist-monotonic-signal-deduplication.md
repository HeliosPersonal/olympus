---
id: "T3"
title: "Persist monotonic signal deduplication"
layer: "migration"
deps: ["T1"]
blocks: ["T4"]
acs: ["AC-03"]
files_hint: ["docs/features/incident-triage/migrations/01_create_operational_incidents.up.sql", "docs/features/incident-triage/migrations/01_create_operational_incidents.down.sql", "incident-triage/store.js", "test/incident-signal-dedup.test.js"]
owner: "Balanced implementer"
estimate: "S"
context_budget: "S"
status: "todo"
step: ""
---

# T3 — Persist monotonic signal deduplication

## Place in the sequence

Wave 2. Requires T1 (Normalize and validate a typed signal). Blocks T4 (Corroborate version and evidence freshness).

## Why (user story)

### US-03: Collapse repeated delivery into one incident

**As a** Operator
**I want** to see one scoped incident for duplicate delivery
**So that** retries do not multiply findings

spec.md §4, US-03, verbatim — [story](../spec.md#us-03-collapse-repeated-delivery-into-one-incident).

## Inlined context

Store canonical payload digest and unique receipt. Record first/last observation times using min/max so late evidence cannot undo later status. Scope fingerprint by source rule, project, environment and verified digest when known.

Verify signal provenance and deduplicate by stable project-scoped identity. Work against synthetic inputs and isolate provider effects. Keep workspace scope and sanitized evidence. Resolve a contradiction against the sources before building.

sad.md §§5–6, T3, abridged — [SAD §§5–6](../sad.md#5-building-block-view) · [ADR 0001](../adr/0001-verify-signal-provenance-and-deduplicate-by-stable-project-scoped-identity.md).

## Data delta

Staged SQL: [up](../migrations/01_create_operational_incidents.up.sql) and [down](../migrations/01_create_operational_incidents.down.sql). Promote together using the repository migration convention. Revert on a disposable fixture only.

See `operational_signal_receipts`, `operational_incidents` in the [data model](../data-model.md#entities) for field and key definitions applicable to this operation.

data-model.md §Entities, active operation, abridged.

Persist the unique receipt and incident rollup in one transaction.

sad.md §5, T3, abridged — [building blocks](../sad.md#5-building-block-view).

## API contract

Internal — no API surface owned by this card. Preserve the documented provider and service boundaries.

sad.md §5, T3, abridged — [interface](../sad.md#5-building-block-view).

## Acceptance criteria

### AC-03 (US-03) — domain invariant

**Given** the same authorized source repeats an observation using the same event identity
**When** Olympus processes both deliveries
**Then** one observation is recorded, and reusing that identity with conflicting content is rejected

spec.md §5, AC-03, verbatim — [criterion](../spec.md#5-acceptance-criteria).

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

sad.md §6, T3, abridged — [runtime](../sad.md#6-runtime-view).

## Definition of Done

- Apply and revert the staged migration on an isolated SQLite fixture without changing legacy workspace rows, then pass test/incident-signal-dedup.test.js.

The named integration check “collapse concurrent duplicate signal deliveries” passes and the task records build and relevant suite output.

[Named test and fixture guidance](../test-plan.md#ac-coverage). Report skipped live verification explicitly. Execute only authorized changes within the listed task paths.
