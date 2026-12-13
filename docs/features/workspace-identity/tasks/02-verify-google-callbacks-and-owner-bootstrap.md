---
id: "T2"
title: "Verify Google callbacks and owner bootstrap"
layer: "ports"
deps: ["T1"]
acs: ["AC-01", "AC-02"]
files_hint: ["identity/google.js", "identity/auth-routes.js", "test/workspace-google-auth.test.js"]
status: "todo"
blocks: ["T3", "T4"]
owner: "Balanced implementer"
estimate: "S"
step: ""
---

# T2 — Verify Google callbacks and owner bootstrap

## Scope

Implement the verified OIDC callback boundary using a synthetic provider fixture, expiry and replay protection, stable issuer/subject resolution and a safe relative return route. Show that invalid or mismatched identities establish zero privileged sessions.

Acceptance: AC-01, AC-02. Named checks: WI-T01.

Dependencies: T1.

## Completion evidence

- Execute the named acceptance tests before marking the task complete.
- Record the actual build, tests and fixture or live-gate status.
- Obtain independent review and update this card and its tracker together.

## References

[Canonical acceptance](../spec.md#3-user-stories-and-acceptance) · [Design](../sad.md) · [Sequences](../sequences.md) · [API](../contracts/openapi.yaml) · [Verification plan](../test-plan.md)
