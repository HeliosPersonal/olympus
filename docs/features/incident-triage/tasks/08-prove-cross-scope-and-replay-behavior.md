---
id: "T8"
title: "Prove cross-scope and replay behavior"
layer: "tests"
deps: ["T7"]
blocks: []
acs: ["AC-08"]
files_hint: ["tests/incident-triage.spec.js", "test/fixtures/incident-triage/"]
owner: "Balanced test author"
estimate: "S"
context_budget: "S"
status: "todo"
step: ""
---

# T8 — Prove cross-scope and replay behavior

## Place in the sequence

Wave 7. Requires T7 (Build the real incident review states). Blocks None.

## Why (user story)

### US-08: Keep unrelated rollout signals separate

**As a** Operator
**I want** to see incidents grouped only in the same target scope
**So that** a staging event does not become a production finding

spec.md §4, US-08, verbatim — [story](../spec.md#us-08-keep-unrelated-rollout-signals-separate).

## Inlined context

Build synthetic event streams with same fingerprints across targets, concurrent duplicate ID deliveries, denied writer, stale events and unavailable enrichment. Assert zero deployment calls.

Verify signal provenance and deduplicate by stable project-scoped identity. Work against synthetic inputs and isolate provider effects. Keep workspace scope and sanitized evidence. Resolve a contradiction against the sources before building.

sad.md §§5–6, T8, abridged — [SAD §§5–6](../sad.md#5-building-block-view) · [ADR 0001](../adr/0001-verify-signal-provenance-and-deduplicate-by-stable-project-scoped-identity.md).

## Data delta

Use isolated source fixtures and ephemeral persistence across retries.

sad.md §5, T8, abridged — [building blocks](../sad.md#5-building-block-view).

## API contract

Internal — no API surface owned by this card. Preserve the documented provider and service boundaries.

sad.md §5, T8, abridged — [interface](../sad.md#5-building-block-view).

## Acceptance criteria

### AC-08 (US-08) — cross-context

**Given** similar observations arrive for different projects or environments
**When** Olympus processes recurrence and later replays
**Then** the separate target scopes retain their own findings, evidence and links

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

The named e2e-through-UI check “keep different targets separate across replay” passes and the task records build and relevant suite output.

[Named test and fixture guidance](../test-plan.md#ac-coverage). Report skipped live verification explicitly. Execute only authorized changes within the listed task paths.
