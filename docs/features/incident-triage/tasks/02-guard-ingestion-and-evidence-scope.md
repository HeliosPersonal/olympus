---
id: "T2"
title: "Guard ingestion and evidence scope"
layer: "ports"
deps: ["T1"]
blocks: ["T4"]
acs: ["AC-02"]
files_hint: ["src/server/portal-api.js", "incident-triage/ingestion.js", "test/incident-source-auth.test.js"]
owner: "Balanced implementer with independent judgment review"
estimate: "S"
context_budget: "S"
status: "todo"
step: ""
---

# T2 — Guard ingestion and evidence scope

## Place in the sequence

Wave 2. Requires T1 (Normalize and validate a typed signal). Blocks T4 (Corroborate version and evidence freshness).

## Why (user story)

### US-02: Reject evidence from an untrusted source

**As a** Operator
**I want** to trust that inbox evidence came from an approved source
**So that** unrelated systems cannot flood or spoof my backlog

spec.md §4, US-02, verbatim — [story](../spec.md#us-02-reject-evidence-from-an-untrusted-source).

## Inlined context

Authenticate source before any workspace or evidence lookup; derive tenant/scope from server binding independent of payload. Derive first live settings from verified staged pilot, without requiring them in tests.

Verify signal provenance and deduplicate by stable project-scoped identity. Work against synthetic inputs and isolate provider effects. Keep workspace scope and sanitized evidence. Resolve a contradiction against the sources before building.

sad.md §§5–6, T2, abridged — [SAD §§5–6](../sad.md#5-building-block-view) · [ADR 0001](../adr/0001-verify-signal-provenance-and-deduplicate-by-stable-project-scoped-identity.md).

## Data delta

The signal port checks the configured source identity and allowed project/environment claims.

sad.md §5, T2, abridged — [building blocks](../sad.md#5-building-block-view).

## API contract

Resolve request and response types against [OpenAPI](../contracts/openapi.yaml).

contracts/openapi.yaml paths, active operation, abridged.

POST /api/operations/signals accepts authenticated sourceId, eventId, typed observable, occurredAt, projectId, environment and optional observedDigest. GET /api/projects/:projectId/incidents lists incident summaries with environment/status filters. POST /api/projects/:projectId/incidents/:id/link-task confirms the evidence-backed issue in the current revision. 403 denies unauthorized source/role, 409 reports conflicting event reuse or stale state, 422 reports invalid/unbound targets.

sad.md §5, T2, abridged — [interface](../sad.md#5-building-block-view).

## Acceptance criteria

### AC-02 (US-02) — authorization

**Given** an unapproved source submits a signal for any project
**When** Olympus receives the request
**Then** the system denies ingestion and keeps incident state unchanged

spec.md §5, AC-02, verbatim — [criterion](../spec.md#5-acceptance-criteria).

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

sad.md §6, T2, abridged — [runtime](../sad.md#6-runtime-view).

## Definition of Done

The named integration check “untrusted source cannot enqueue evidence” passes and the task records build and relevant suite output.

[Named test and fixture guidance](../test-plan.md#ac-coverage). Report skipped live verification explicitly. Execute only authorized changes within the listed task paths.
