---
status: Accepted
owner: "Olympus owner"
reviewers: []
updated_at: "2026-12-27"
feature_size: "unclassified"
ticket: "T14"
---

# 0003 — Archive projects and remove payloads while retaining audit history

- **Status:** Accepted
- **Date:** 2026-12-27
- **Deciders:** Olympus owner, readiness interview

## Context

The original AC-14 called for deleting project rows. The execution and audit histories are append-only.

## Decision drivers

- Stop new work and remove project payload access while preserving the audit trail.

## Considered options

1. Archiving followed by binding revocation and payload removal preserves immutable history.
2. Full database purge would require a separate design for append-only rows and backup retention. Archive-only would retain payloads.

## Decision outcome

Archive the project, revoke its external bindings and remove artifact and transcript payloads. Retain the minimum execution and audit metadata. Specify how restore honours a completed removal before promotion.

## Consequences

**Positive**

- Payloads become unavailable while the audit trail survives.

**Negative**

- Restore must reconcile prior removals and retained metadata needs a defined boundary.

**Neutral**

- A separate full-row purge is outside this decision.

## Links

- [Spec](../spec.md) (AC-14)
- [SAD](../sad.md#runtime-boundaries)
- [T14](../tasks/t14.md)
- [Readiness interview](../../../idea-brief.md)
