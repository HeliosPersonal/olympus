# API design reconciliation — Workspace identity

| Interface | Contract and state | Verification |
|---|---|---|
| Google sign-in and callback | One-time state, PKCE and nonce correlate a verified subject to a configured workspace membership. Use the existing cookie wire name with distinct server-validated live sessions. | WI-T01 tests wrong issuer, audience, subject, replay and unsafe redirects. |
| Account and session view | Return the current role, redacted own-session metadata and same-origin anti-CSRF value. Return `no-store` on account reads. | WI-T03 and WI-T04 cover authorized access, token misuse, denied observer writes and locale. |
| Owner membership and session revocation | Require current role and version at each protected boundary. Audit the actor and outcome without preserving auth material. | WI-T02 and WI-T05 cover replay, scoped revocation and sanitized records. |

[OpenAPI](openapi.yaml), [events](events.md), [data model](../data-model.md), [test plan](../test-plan.md). Verify real provider and route parity only after implementing and authorizing the corresponding gate.
