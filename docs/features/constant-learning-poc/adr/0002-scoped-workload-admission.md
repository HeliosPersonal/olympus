---
status: Accepted
owner: "Olympus owner"
reviewers: []
updated_at: "2026-12-27"
feature_size: "unclassified"
ticket: "T19"
---

# 0002 — Prepare scoped admission in Helios before the live isolation check

- **Status:** Accepted
- **Date:** 2026-12-27
- **Deciders:** Olympus owner, readiness interview

## Context

The existing namespace is shared. The release Role limits object names, while workload admission must constrain permitted template changes. T6 excluded admission policy and T14 needs a reviewed policy revision.

## Decision drivers

- Preserve project scope and the existing workload identity where enforceable.

## Considered options

1. A separate Helios fixture card renders and tests enforcement for the named workload.
2. Moving the project first would add a namespace and binding migration.

## Decision outcome

Keep the current namespace and prove scoped enforcement in a separate Helios fixture card. T14 owns installation with its own owner approval and verifies the live revision. A failed isolation proof requires a separate namespace migration plan.

## Consequences

**Positive**

- The release identity stays scoped and migration is avoidable when the policy passes.

**Negative**

- A protected Helios policy needs independent review and owner merge.

**Neutral**

- T13 retains responsibility for the phased credential transition.

## Links

- [Spec](../spec.md) (AC-14)
- [SAD](../sad.md#runtime-boundaries)
- [T19](../tasks/t19.md)
- [Readiness interview](../../../idea-brief.md)
