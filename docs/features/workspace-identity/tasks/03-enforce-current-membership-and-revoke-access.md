---
id: "T3"
title: "Enforce current membership and revoke access"
layer: "app"
deps: ["T1", "T2"]
acs: ["AC-03", "AC-04", "AC-05"]
files_hint: ["identity/policy.js", "identity/memberships.js", "src/server/portal-api.js", "test/workspace-access-policy.test.js"]
status: "todo"
blocks: ["T4", "T5"]
owner: "Balanced implementer"
estimate: "S"
step: ""
---

# T3 — Enforce current membership and revoke access

## Scope

Guard direct project and workspace commands with current role, scope and session status. Wire explicit observer enrollment and revocation with idempotent audit and no partial writes. Run the denied-action matrix and verify both stale observer sessions become unusable.

Acceptance: AC-03, AC-04, AC-05. Named checks: WI-T02, WI-T03.

Dependencies: T1, T2.

## Completion evidence

- Execute the named acceptance tests before marking the task complete.
- Record the actual build, tests and fixture or live-gate status.
- Obtain independent review and update this card and its tracker together.

## References

[Canonical acceptance](../spec.md#3-user-stories-and-acceptance) · [Design](../sad.md) · [Sequences](../sequences.md) · [API](../contracts/openapi.yaml) · [Verification plan](../test-plan.md)
