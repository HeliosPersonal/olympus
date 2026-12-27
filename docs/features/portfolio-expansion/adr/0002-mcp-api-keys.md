---
status: Accepted
owner: "Olympus owner"
reviewers: []
updated_at: "2026-12-27"
feature_size: "unclassified"
ticket: "T11"
---

# 0002 — Use dedicated Olympus API keys for the MCP client

- **Status:** Accepted
- **Date:** 2026-12-27
- **Deciders:** Olympus owner, readiness interview

## Context

The MCP server needs a separate machine identity. The owner selected dedicated Olympus API keys after considering Keycloak.

## Decision drivers

- Keep reads and draft writes project-scoped and leave execution and release decisions with the owner.

## Considered options

1. Dedicated Olympus keys require an issuance and revocation boundary in Olympus.
2. A dedicated Keycloak machine identity would reuse the identity provider and require a new client and scope mapping.

## Decision outcome

Use dedicated owner-managed Olympus API keys bound to one project and MCP read/draft capabilities. The design must define expiry, issuance, secure storage, revocation and audit before implementation.

## Consequences

**Positive**

- Olympus can manage project keys and revoke them without changing human authentication.

**Negative**

- Olympus owns the lifecycle and needs independent security review.

**Neutral**

- Keycloak stays the authority for human sessions. The in-portal assistant stays deferred under ARCH-21.

## Links

- [Spec](../spec.md) (AC-11)
- [SAD](../sad.md#runtime-boundaries)
- [T11](../tasks/t11.md)
- [Readiness interview](../../../idea-brief.md)
