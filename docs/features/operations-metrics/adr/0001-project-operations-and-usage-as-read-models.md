# Project operations and usage as read models

Status: Proposed

## Context

Coverage and cost data changes often and can arrive late. Gates, run records and incident writes already have independent owners.

## Decision

Use deduplicated events and replayable scoped projections. Join across product boundaries with explicit references. The projection can report missing evidence without treating it as health and can reconcile usage without claiming provider-billed totals from a calculated estimate.

## Consequences

Compared with querying sources on each page load, replayable projections preserve history and converge after transient source failures. They require a cursor, idempotent handlers and retention controls. Compared with turning the projection into the release authority, a separate read model preserves existing gated semantics. Cross-boundary links can remain temporarily unresolved.
