---
id: "T1"
title: "Read canonical repository metadata"
layer: "ports"
deps: []
blocks: ["T2"]
acs: ["AC-01"]
files_hint: ["project-onboarding/provider.js", "test/project-onboarding-provider.test.js"]
owner: "Balanced implementer"
estimate: "S"
context_budget: "S"
status: "todo"
step: ""
---

# T1 — Read canonical repository metadata

## Place in the sequence

Wave 1. Requires None. Blocks T2 (Normalize candidate delivery evidence).

## Why (user story)

### US-01: Discover a repository by identity

**As a** Owner
**I want** to preview an authorized repository
**So that** I can see the exact repository and commit I am connecting

spec.md §4, US-01, verbatim — [story](../spec.md#us-01-discover-a-repository-by-identity).

## Inlined context

Resolve repository identity at the configured provider and read metadata only. Select the least expensive suitable role for provider fixture work.

Use read-only review before local registration. Work against synthetic inputs and isolate provider effects. Keep workspace scope and sanitized evidence. Resolve a contradiction against the sources before building.

sad.md §§5–6, T1, abridged — [SAD §§5–6](../sad.md#5-building-block-view) · [ADR 0001](../adr/0001-use-read-only-review-before-local-registration.md).

## Data delta

Provider adapter takes a structured repository identifier and returns a canonical ID plus discovery SHA.

sad.md §5, T1, abridged — [building blocks](../sad.md#5-building-block-view).

## API contract

Resolve request and response types against [OpenAPI](../contracts/openapi.yaml).

contracts/openapi.yaml paths, active operation, abridged.

POST /api/projects/onboarding/preview accepts a structured GitHub owner/repository identifier and optional ref. GET /api/projects/onboarding/:previewId reads the owner-visible preview. POST /api/projects/onboarding/:previewId/confirm accepts expectedRevision, environment bindings and an optional existing projectId. 403 denies observer mutation, 409 reports duplicate or stale revisions, 422 reports missing/invalid evidence or mismatched bindings. Return sanitized messages and never echo provider credentials.

sad.md §5, T1, abridged — [interface](../sad.md#5-building-block-view).

## Acceptance criteria

### AC-01 (US-01) — happy path

**Given** an owner selects a repository accessible through the configured installation
**When** they request discovery
**Then** Olympus shows the canonical repository and pinned source revision

spec.md §5, AC-01, verbatim — [criterion](../spec.md#5-acceptance-criteria).

## Checklist

- Resolve the supplied branch or current provider default to a canonical baseRef and an observed discoverySha. Reject a tag or raw commit as the configured execution branch.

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

The named contract check “read fixtures from provider” passes and the task records build and relevant suite output.

[Named test and fixture guidance](../test-plan.md#ac-coverage). Report skipped live verification explicitly. Execute only authorized changes within the listed task paths.
