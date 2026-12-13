# Data model — Workspace identity

| Record | Identity and attributes | Invariants |
|---|---|---|
| Workspace identity | Internal identity ID, verified issuer and subject, allowed display name and optional masked provider hint. | Unique issuer/subject. Email and display name are presentation fields and cannot create membership. |
| Membership | Workspace ID, identity ID, role `owner` or `observer`, status, revision and disabled timestamp. | Unique workspace/identity. Atomic first-owner claim. Revision advances on authorization changes. |
| Authorization request | Hashed one-time state, nonce, protected verifier, prevalidated return route, expiry and consumed state. | Single-use, time-bounded, isolated from audit and browser payload shapes. |
| Session | Hashed opaque ID, membership revision, issued and last-seen times, absolute expiry, optional redacted device label and revoke marker. | Lookup checks expiry and current active membership. No external token in session projection. |
| Security event | Event ID, optional actor, workspace and authorized project context, action, outcome, time and correlation ID. | Append-only. Records classified failure reason, not payload, secrets or session ID. Scope each read. |

Pilot storage uses a dedicated transactional migration for these records and preserves unrelated workspace rows. Coverage tests include clean apply, representative pre-existing database, rollback on fixture, concurrent bootstrap, identity enumeration and session replay. Keep the existing demo account and task namespace separate. Do not copy simulated identities into authorized workspace memberships. [Access events](contracts/events.md) are internal audit records, not external provider authority.
