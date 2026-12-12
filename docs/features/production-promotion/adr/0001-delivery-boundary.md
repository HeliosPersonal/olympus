---
status: Accepted
owner: "Olympus release lead"
reviewers: ["Implementation reviewer", "Release reviewer"]
updated_at: "2026-12-12"
feature_size: "L"
ticket: "Olympus roadmap 6"
---

# 0001 — Bind approval to the staged digest and enforce it before production writes

## Context

The live pilot is Constant Learning. Helios owns desired deployment state, GitHub Actions applies it and production requires manual approval. Preserve existing production until the owner authorizes a reviewed transition. Dispatch fields are requests, never authorization proof.

## Decision drivers

Owner visibility, exact artifact identity, narrowly scoped deployment access and a recoverable transition on the existing Helios cluster.

## Considered options

- Keep application branch activity as sufficient deployment authority.
- Make the Helios deployment path authoritative and verify the target and artifact at the boundary.
- Introduce a GitOps reconciler at this stage.

## Decision outcome

Use the authoritative Helios record and GitHub Actions for this pilot. Olympus records an authenticated manual decision, GitHub Actions verifies the exact approved desired change before applying, and production observation correlates to the same candidate. Legacy write authority is gated or removed during the explicitly authorized transition.

This ADR accepts the planning seam. It does not record owner authorization for any live mutation. Production gate is proposed as repository protection plus a verified workflow-side approval check. Exact GitHub settings and identity mechanism depend on the verified organization and runner configuration. Select and test a dedicated protected-workflow identity and trusted transport before live promotion.

## Consequences

Git and CI provide traceability while the portal retains evidence and operator decisions. Live checks can block rollout separately from fixture development. Revisit the adapter after a completed pilot.

## Links

[Spec](../spec.md) · [Design](../sad.md) · [Roadmap](../../../roadmap.md)
