---
id: "T7"
title: "Build the real incident review states"
layer: "ui"
deps: ["T6"]
blocks: ["T8"]
acs: ["AC-07"]
files_hint: ["src/ui/operations.jsx", "tests/incident-triage.spec.js"]
owner: "Balanced implementer"
estimate: "S"
context_budget: "S"
status: "todo"
step: ""
---

# T7 — Build the real incident review states

## Place in the sequence

Wave 6. Requires T6 (Expose guarded incident actions). Blocks T8 (Prove cross-scope and replay behavior).

## Why (user story)

### US-07: Review evidence before creating work

**As a** Owner
**I want** to see expected evidence and redaction boundaries
**So that** I can choose whether a backlog follow-up is warranted

spec.md §4, US-07, verbatim — [story](../spec.md#us-07-review-evidence-before-creating-work).

## Inlined context

Use SCR-01 and SCR-02 from the [screen manifest](../screens.md) and their listed states.

screens.md §Screens, SCR-01 and SCR-02, abridged.

Reuse Monitoring inbox, detail panels, Tags, environment filters and task links. Add unavailable, unverified, verified, linked, dismissed and empty states only if backed by defined transitions; first slice needs unavailable, unverified, verified, linked and empty.

Verify signal provenance and deduplicate by stable project-scoped identity. Work against synthetic inputs and isolate provider effects. Keep workspace scope and sanitized evidence. Resolve a contradiction against the sources before building.

sad.md §§5–6, T7, abridged — [SAD §§5–6](../sad.md#5-building-block-view) · [ADR 0001](../adr/0001-verify-signal-provenance-and-deduplicate-by-stable-project-scoped-identity.md).

## Data delta

Read sanitized incident summaries and expose confirmation only for an eligible owner.

sad.md §5, T7, abridged — [building blocks](../sad.md#5-building-block-view).

## API contract

Resolve request and response types against [OpenAPI](../contracts/openapi.yaml).

contracts/openapi.yaml paths, active operation, abridged.

POST /api/operations/signals accepts authenticated sourceId, eventId, typed observable, occurredAt, projectId, environment and optional observedDigest. GET /api/projects/:projectId/incidents lists incident summaries with environment/status filters. POST /api/projects/:projectId/incidents/:id/link-task confirms the evidence-backed issue in the current revision. 403 denies unauthorized source/role, 409 reports conflicting event reuse or stale state, 422 reports invalid/unbound targets.

sad.md §5, T7, abridged — [interface](../sad.md#5-building-block-view).

## Acceptance criteria

### AC-07 (US-07) — error

**Given** a signal report contains unsupported or sensitive payload fields
**When** the owner opens its incident detail view
**Then** Olympus shows only permitted evidence and explains when the finding is unverified

spec.md §5, AC-07, verbatim — [criterion](../spec.md#5-acceptance-criteria).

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

sad.md §6, T7, abridged — [runtime](../sad.md#6-runtime-view).

## Definition of Done

The named e2e-through-UI check “keep sensitive evidence out of review” passes and the task records build and relevant suite output.

[Named test and fixture guidance](../test-plan.md#ac-coverage). Report skipped live verification explicitly. Execute only authorized changes within the listed task paths.
