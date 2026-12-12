---
status: Accepted
owner: "Olympus delivery lead"
reviewers: ["Implementation reviewer", "Release reviewer"]
updated_at: "2026-12-12"
feature_size: "L"
ticket: "Olympus roadmap 1–2"
---

# 0001 — Use Helios desired state and GitHub Actions for the first live deployment

## Context

GitHub Actions applies Helios desired state. Constant Learning builds and tests the source and publishes the digest. The current production deployment remains intact during the staging pilot.

## Decision drivers

Owner visibility, exact artifact identity, narrowly scoped deployment access and a recoverable transition on the existing Helios cluster.

## Considered options

- Keep application branch activity as sufficient deployment authority.
- Make the Helios deployment path authoritative and verify the target and artifact at the boundary.
- Introduce a GitOps reconciler at this stage.

## Decision outcome

Use the authoritative Helios record and GitHub Actions for this pilot. Use one desired record per project and environment in Helios. Build and test in the application repo. The Helios workflow reads the desired commit and applies only the pinned digest to the authorized namespace. Azure-backed Terraform stays in the infrastructure boundary.

This ADR accepts the planning seam. It does not record owner authorization for any live mutation. Use a dedicated staging namespace and explicit target binding. Its final DNS, bot, database and credential references may be decided after preflight. Existing shared infrastructure remains owned by Helios.

## Consequences

Git and CI provide traceability while the portal retains evidence and operator decisions. Live checks can block rollout separately from fixture development. Revisit the adapter after a completed pilot.

## Links

[Spec](../spec.md) · [Design](../sad.md) · [Roadmap](../../../roadmap.md)
