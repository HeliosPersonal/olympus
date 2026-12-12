---
id: "T1"
title: "Normalize and validate a typed signal"
layer: "domain"
deps: []
blocks: ["T2", "T3"]
acs: ["AC-01"]
files_hint: ["incident-triage/signals.js", "test/incident-signal.test.js"]
owner: "Fast implementer; escalate if fixtures fail"
estimate: "S"
context_budget: "S"
status: "todo"
step: ""
---

# T1 — Normalize and validate a typed signal

## Place in the sequence

Wave 1. Requires None. Blocks T2 (Guard ingestion and evidence scope), T3 (Persist monotonic signal deduplication).

## Why (user story)

### US-01: Accept a scoped operational signal

**As a** Operator
**I want** to receive a summarized deployment or service signal
**So that** I can tie the finding to a known environment

spec.md §4, US-01, verbatim — [story](../spec.md#us-01-accept-a-scoped-operational-signal).

## Inlined context

Validate source metadata, timestamps, enum rule and typed summaries. Reject unknown environment and allowlist text/locator fields before storage or inference; fixtures use synthetic events.

Verify signal provenance and deduplicate by stable project-scoped identity. Work against synthetic inputs and isolate provider effects. Keep workspace scope and sanitized evidence. Resolve a contradiction against the sources before building.

sad.md §§5–6, T1, abridged — [SAD §§5–6](../sad.md#5-building-block-view) · [ADR 0001](../adr/0001-verify-signal-provenance-and-deduplicate-by-stable-project-scoped-identity.md).

## Data delta

No DB changes. This card defines inputs for the corresponding guarded persistence task.

Accept bounded signal shape and normalize environment, origin, observed digest and time.

sad.md §5, T1, abridged — [building blocks](../sad.md#5-building-block-view).

## API contract

Internal — no API surface owned by this card. Preserve the documented provider and service boundaries.

sad.md §5, T1, abridged — [interface](../sad.md#5-building-block-view).

## Acceptance criteria

### AC-01 (US-01) — happy path

**Given** an approved evidence source reports a signal for a configured project environment
**When** Olympus receives the observation
**Then** the incident inbox shows its source, project and environment

spec.md §5, AC-01, verbatim — [criterion](../spec.md#5-acceptance-criteria).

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

sad.md §6, T1, abridged — [runtime](../sad.md#6-runtime-view).

## Definition of Done

The named unit check “record a typed signal for a known environment” passes and the task records build and relevant suite output.

[Named test and fixture guidance](../test-plan.md#ac-coverage). Report skipped live verification explicitly. Execute only authorized changes within the listed task paths.
