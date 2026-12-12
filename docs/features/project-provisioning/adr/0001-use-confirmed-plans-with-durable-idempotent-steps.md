---
status: "Accepted"
owner: "Olympus architecture"
reviewers: []
updated_at: "2026-12-12"
feature_size: "L"
ticket: "Roadmap"
---

# 0001 — Use confirmed plans with durable idempotent steps

## Context

The owner wants to create a new application with a short brief and environment choices. The existing project dialog previews simulated effects only. The first operational version previews a versioned starter and prepares the repository and desired-state change after explicit authorization.

## Decision drivers

Explicit authorization, auditable revisions, reliable replay and a portable task contract.

## Considered options

- Use confirmed plans with durable idempotent steps.
- Make a synchronous create call that relies on best-effort cleanup.

## Decision outcome

Use confirmed plans with durable idempotent steps. This is a delegated implementation design decision. Owner-confirmed constraints are recorded in [the idea brief](../../../idea-brief.md#7-recommendation). Live enablement requires authorized credentials and scope.

## Consequences

The plan can be reviewed and retried. Partial external resources remain visible until a later authorized reconciliation completes them.

## Links

- [Feature specification](../spec.md)
- [Feature architecture](../sad.md)
