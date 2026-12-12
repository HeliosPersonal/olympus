---
id: "T4"
title: "Persist previews with revision checks"
layer: "migration"
deps: ["T2"]
blocks: ["T5"]
acs: ["AC-04"]
files_hint: ["docs/features/project-onboarding/migrations/01_create_onboarding_records.up.sql", "docs/features/project-onboarding/migrations/01_create_onboarding_records.down.sql", "project-onboarding/previews.js", "test/project-preview-store.test.js"]
owner: "Balanced implementer"
estimate: "S"
context_budget: "S"
status: "todo"
step: ""
---

# T4 — Persist previews with revision checks

## Place in the sequence

Wave 3. Requires T2 (Normalize candidate delivery evidence). Blocks T5 (Confirm exactly one registration).

## Why (user story)

### US-04: Resume a saved import review

**As a** Owner
**I want** to restore my preview
**So that** I can finish registration after reopening the portal

spec.md §4, US-04, verbatim — [story](../spec.md#us-04-resume-a-saved-import-review).

## Inlined context

Use a bounded expiry and workspace revision; freeze normalized output so refresh is repeatable. A new preview never changes active project state.

Use read-only review before local registration. Work against synthetic inputs and isolate provider effects. Keep workspace scope and sanitized evidence. Resolve a contradiction against the sources before building.

sad.md §§5–6, T4, abridged — [SAD §§5–6](../sad.md#5-building-block-view) · [ADR 0001](../adr/0001-use-read-only-review-before-local-registration.md).

## Data delta

Staged SQL: [up](../migrations/01_create_onboarding_records.up.sql) and [down](../migrations/01_create_onboarding_records.down.sql). Promote together using the repository migration convention. Revert on a disposable fixture only.

See `onboarding_previews`, `repository_registrations` in the [data model](../data-model.md#entities) for field and key definitions applicable to this operation.

data-model.md §Entities, active operation, abridged.

Persist preview ID, owner workspace, normalized evidence, revision and expiry.

sad.md §5, T4, abridged — [building blocks](../sad.md#5-building-block-view).

## API contract

Internal — no API surface owned by this card. Preserve the documented provider and service boundaries.

sad.md §5, T4, abridged — [interface](../sad.md#5-building-block-view).

## Acceptance criteria

### AC-04 (US-04) — happy path

**Given** a discovery preview was saved for the owner
**When** they return to the same review
**Then** Olympus shows the same pinned revision until the preview expires or is replaced

spec.md §5, AC-04, verbatim — [criterion](../spec.md#5-acceptance-criteria).

## Checklist

- Persist baseRef with its discoverySha and evidence; never infer a branch from a commit SHA.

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

- Apply and revert the staged migration on an isolated SQLite fixture without changing legacy workspace rows, then pass test/project-preview-store.test.js.

The named integration check “restore and expire a pinned inventory preview” passes and the task records build and relevant suite output.

[Named test and fixture guidance](../test-plan.md#ac-coverage). Report skipped live verification explicitly. Execute only authorized changes within the listed task paths.
