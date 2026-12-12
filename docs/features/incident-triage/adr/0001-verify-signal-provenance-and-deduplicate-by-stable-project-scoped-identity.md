---
status: "Accepted"
owner: "Olympus architecture"
reviewers: []
updated_at: "2026-12-12"
feature_size: "M"
ticket: "Roadmap"
---

# 0001 — Verify signal provenance and deduplicate by stable project-scoped identity

## Context

After the staging and release pilots, the owner needs repeated deployment and service failures to arrive as evidence-backed findings. The current Olympus demo advances known scenarios from synthetic readings. The bounded operational slice accepts an allowlisted verified source, correlates evidence and offers a deduplicated backlog issue under an explicit review step.

## Decision drivers

Explicit authorization, auditable revisions, reliable replay and a portable task contract.

## Considered options

- Verify signal provenance and deduplicate by stable project-scoped identity.
- Create one backlog task per ingestion event.

## Decision outcome

Verify signal provenance and deduplicate by stable project-scoped identity. This is a delegated implementation design decision. Owner-confirmed constraints are recorded in [the idea brief](../../../idea-brief.md#7-recommendation). Live enablement requires authorized credentials and scope.

## Consequences

Repeated events can add evidence to the same incident. Unknown versions remain explicit and correlation may require review.

## Links

- [Feature specification](../spec.md)
- [Feature architecture](../sad.md)
