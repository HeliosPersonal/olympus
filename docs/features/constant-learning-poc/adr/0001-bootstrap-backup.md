---
status: Accepted
owner: "Olympus owner"
reviewers: []
updated_at: "2026-12-27"
feature_size: "unclassified"
ticket: "T18"
---

# 0001 — Back up an empty database through a dedicated fixture card

- **Status:** Accepted
- **Date:** 2026-12-27
- **Deciders:** Olympus owner, readiness interview

## Context

T12 requires a verified backup before the first production migration. The existing backup cannot read the absent migration ledger in an empty schema.

## Decision drivers

- Keep the standard migration gate and prove restore on disposable PostgreSQL.

## Considered options

1. A dedicated Olympus fixture card keeps the existing backup workflow and owns the bootstrap case.
2. A one-off Helios backup job would maintain a second backup procedure.

## Decision outcome

Use a separate Olympus fixture card and run the real backup and restore, then pass the standard migration gate before T12.

## Consequences

**Positive**

- A reproducible first install shares the backup format and checks.

**Negative**

- T12 must wait for the fixture and the corrected backup image.

**Neutral**

- Routine backups retain the existing database role, format and freshness gate.

## Links

- [Spec](../spec.md) (AC-12)
- [SAD](../sad.md#runtime-boundaries)
- [T18](../tasks/t18.md)
- [Readiness interview](../../../idea-brief.md)
