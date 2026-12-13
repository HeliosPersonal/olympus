---
status: Draft
workstream: W01
---

# Specification — Workspace identity and access

## 1. Context and objective

A real Olympus workspace needs a verified human identity, current workspace membership and consistent authorization. The current [portal](../../../src/server/portal-api.js) includes demo roles and an in-process session map. The target follows [PR-11 and PR-13](../../prd.md), [W01](../../product-workstreams.md#w01--identity-and-workspace-access) and [PA-01](../../product-acceptance.md#end-to-end-acceptance). Existing onboarding and execution permissions remain domain checks alongside this shared authentication decision.

## 2. Scope and roles

The owner is an explicitly designated human with administrative membership. Observers read permitted workspace and project projections and can manage a browser-local language preference. The owner manages observer access and sessions. Provider workloads have separate grants. Delegated admin invitation, password-based real login, automated organization sync and inferred membership from domain or email are outside this package.

## 3. User stories and acceptance

| Story | Acceptance | Observable result |
|---|---|---|
| US-01 · Sign in and bootstrap | AC-01 | A configured Google issuer and subject can claim the first owner membership exactly once, including racing valid callbacks. A different or unconfigured identity gains no membership. |
| US-01 · Sign in and bootstrap | AC-02 | Missing configuration, denial, wrong issuer/audience, invalid or expired state/nonce, reused callback, and untrusted return destinations produce a clear sign-in outcome and no privileged session. A safe intended workspace URL survives an expired session. |
| US-02 · Administer observers | AC-03 | An owner can explicitly assign and revoke observer membership by verified subject. Role changes are auditable. Replay is idempotent and a stale revision is rejected. An observer cannot assign access or mutate another account through UI, direct API or command route. |
| US-03 · Authorize every action | AC-04 | Current server-side membership and resource scope authorize each command and projection. An observer has read-only scoped access; a direct task, workflow, integration or release mutation is denied with no change. Out-of-scope identifiers reveal no protected record. |
| US-04 · Inspect identity and sessions | AC-05 | Account settings shows authenticated display name, current role, active sessions and the current device marker. Logout, owner session revocation and membership revocation invalidate affected session use. English is the default and an available alternative persists locally without changing workspace data. |
| US-05 · Verify and audit access | AC-06 | Bootstrap, membership and session security events retain actor, scope, outcome, timestamp and correlation ID. Rejected, expired and revoked requests are traceable without returning secret material or raw provider payloads. |

## 4. Quality and release gates

- PA-01 uses two verified fixture subjects and a scanner across each privileged route family, with zero observed mutation under denied roles, stale sessions and unrelated projects. Real Google access integration remains a separately authorized test.
- Browser checks cover loading, unconfigured provider, rejected provider account, expired session, long names, locale persistence and keyboard focus. Apply the approved accessibility baseline in the [design system](../../design-system.md).
- Retention, idle/absolute timeout and owner recovery procedure are named gates in [clarifications](clarifications.md). Use deterministic fixture time, and avoid using fixture timings as live requirements.

## 5. Design trace

[Architecture](sad.md) · [Flows](sequences.md) · [UX](ux-flows.md) · [Data](data-model.md) · [API](contracts/openapi.yaml) · [Test plan](test-plan.md) · [Task tracker](tasks/tracker.md)
