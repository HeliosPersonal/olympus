---
id: "T4"
title: "Corroborate version and evidence freshness"
layer: "app"
deps: ["T2", "T3"]
blocks: ["T5"]
acs: ["AC-04"]
files_hint: ["incident-triage/correlate.js", "test/incident-correlation.test.js"]
owner: "Balanced implementer"
estimate: "S"
context_budget: "S"
status: "todo"
step: ""
---

# T4 — Corroborate version and evidence freshness

## Place in the sequence

Wave 3. Requires T2 (Guard ingestion and evidence scope), T3 (Persist monotonic signal deduplication). Blocks T5 (Create one linked backlog item).

## Why (user story)

### US-04: Separate verified facts from hypotheses

**As a** Operator
**I want** to see whether a signal was proven against a rollout
**So that** I can act on verified evidence

spec.md §4, US-04, verbatim — [story](../spec.md#us-04-separate-verified-facts-from-hypotheses).

## Inlined context

Correlate only with exact project/environment and related observed digest. Allow separate known/unknown buckets; do not reconcile across tenants. Store the source evidence reference and verification reason.

Verify signal provenance and deduplicate by stable project-scoped identity. Work against synthetic inputs and isolate provider effects. Keep workspace scope and sanitized evidence. Resolve a contradiction against the sources before building.

sad.md §§5–6, T4, abridged — [SAD §§5–6](../sad.md#5-building-block-view) · [ADR 0001](../adr/0001-verify-signal-provenance-and-deduplicate-by-stable-project-scoped-identity.md).

## Data delta

See `operational_signal_receipts`, `operational_incidents` in the [data model](../data-model.md#entities) for field and key definitions applicable to this operation.

data-model.md §Entities, active operation, abridged.

Consume sanitized DeliveryEvidence references; verify project, environment and digest matches.

sad.md §5, T4, abridged — [building blocks](../sad.md#5-building-block-view).

## API contract

Internal — no API surface owned by this card. Preserve the documented provider and service boundaries.

sad.md §5, T4, abridged — [interface](../sad.md#5-building-block-view).

## Acceptance criteria

### AC-04 (US-04) — cross-context

**Given** the reported version is missing or disagrees with delivered evidence
**When** Olympus attempts correlation
**Then** the finding remains unverified and shows the reason without claiming that a particular release caused it

spec.md §5, AC-04, verbatim — [criterion](../spec.md#5-acceptance-criteria).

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

sad.md §6, T4, abridged — [runtime](../sad.md#6-runtime-view).

## Definition of Done

The named contract check “keep missing or mismatched rollout evidence unverified” passes and the task records build and relevant suite output.

[Named test and fixture guidance](../test-plan.md#ac-coverage). Report skipped live verification explicitly. Execute only authorized changes within the listed task paths.
