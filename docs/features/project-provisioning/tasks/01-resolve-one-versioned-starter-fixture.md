---
id: "T1"
title: "Resolve one versioned starter fixture"
layer: "domain"
deps: []
blocks: ["T3"]
acs: ["AC-01"]
files_hint: ["project-provisioning/template.js", "test/provisioning-template.test.js"]
owner: "Fast implementer; escalate if fixtures fail"
estimate: "S"
context_budget: "S"
status: "todo"
step: ""
---

# T1 — Resolve one versioned starter fixture

## Place in the sequence

Wave 1. Requires None. Blocks T3 (Persist a read-only immutable preview).

## Why (user story)

### US-01: Choose a supported private starter

**As a** Owner
**I want** to choose the approved starter
**So that** I can see the exact starter version that will create the project

spec.md §4, US-01, verbatim — [story](../spec.md#us-01-choose-a-supported-private-starter).

## Inlined context

Expose one owner-approved starter catalog entry with immutable version, files checksum and supported environment configuration. Use fixture-starter data; runtime execution remains disabled until credentials are configured.

Use confirmed plans with durable idempotent steps. Work against synthetic inputs and isolate provider effects. Keep workspace scope and sanitized evidence. Resolve a contradiction against the sources before building.

sad.md §§5–6, T1, abridged — [SAD §§5–6](../sad.md#5-building-block-view) · [ADR 0001](../adr/0001-use-confirmed-plans-with-durable-idempotent-steps.md).

## Data delta

No DB changes. This card defines inputs for the corresponding guarded persistence task.

Starter adapter returns a version and digest for a supported template key.

sad.md §5, T1, abridged — [building blocks](../sad.md#5-building-block-view).

## API contract

Internal — no API surface owned by this card. Preserve the documented provider and service boundaries.

sad.md §5, T1, abridged — [interface](../sad.md#5-building-block-view).

## Acceptance criteria

### AC-01 (US-01) — happy path

**Given** an owner provides a valid brief and chooses the supported starter
**When** they generate a preview
**Then** Olympus identifies the starter version and intended private repository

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

The named unit check “pin the selected starter version” passes and the task records build and relevant suite output.

[Named test and fixture guidance](../test-plan.md#ac-coverage). Report skipped live verification explicitly. Execute only authorized changes within the listed task paths.
