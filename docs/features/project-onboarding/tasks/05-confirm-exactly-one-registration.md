---
id: "T5"
title: "Confirm exactly one registration"
layer: "app"
deps: ["T3", "T4"]
blocks: ["T6"]
acs: ["AC-05"]
files_hint: ["project-onboarding/register.js", "test/project-register.test.js"]
owner: "Balanced implementer"
estimate: "S"
context_budget: "S"
status: "todo"
step: ""
---

# T5 — Confirm exactly one registration

## Place in the sequence

Wave 4. Requires T3 (Validate owner binding selections), T4 (Persist previews with revision checks). Blocks T6 (Guard onboarding entry points).

## Why (user story)

### US-05: Register a reviewed project

**As a** Owner
**I want** to confirm a reviewed existing repository
**So that** I can start managing it without duplicate entries

spec.md §4, US-05, verbatim — [story](../spec.md#us-05-register-a-reviewed-project).

## Inlined context

Confirm with a revision precondition and use provider identity uniqueness in the transaction. Preserve active project ID, tasks, draft workflows and pipeline ordering if attaching to a held record.

Use read-only review before local registration. Work against synthetic inputs and isolate provider effects. Keep workspace scope and sanitized evidence. Resolve a contradiction against the sources before building.

sad.md §§5–6, T5, abridged — [SAD §§5–6](../sad.md#5-building-block-view) · [ADR 0001](../adr/0001-use-read-only-review-before-local-registration.md).

## Data delta

See `onboarding_previews`, `repository_registrations` in the [data model](../data-model.md#entities) for field and key definitions applicable to this operation.

data-model.md §Entities, active operation, abridged.

Update catalog identity and chosen bindings in one transaction; emit one audit record per successful transition.

sad.md §5, T5, abridged — [building blocks](../sad.md#5-building-block-view).

## API contract

Internal — no API surface owned by this card. Preserve the documented provider and service boundaries.

sad.md §5, T5, abridged — [interface](../sad.md#5-building-block-view).

## Acceptance criteria

### AC-05 (US-05) — domain invariant

**Given** a repository was already registered or an earlier confirmation completed concurrently
**When** the owner confirms registration again
**Then** Olympus keeps a single project and returns its current registration result

spec.md §5, AC-05, verbatim — [criterion](../spec.md#5-acceptance-criteria).

## Checklist

- Confirm the baseRef from the same authorized preview. A branch rename requires explicit re-confirmation.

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

The named integration check “confirm registration idempotently” passes and the task records build and relevant suite output.

[Named test and fixture guidance](../test-plan.md#ac-coverage). Report skipped live verification explicitly. Execute only authorized changes within the listed task paths.
