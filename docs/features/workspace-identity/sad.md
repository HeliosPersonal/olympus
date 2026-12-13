---
status: Draft
target_surfaces: [web-frontend, backend-service]
---

# Architecture — Workspace identity and access

## 1. Introduction and goals

Provide the human entry point defined in the [target architecture](../../ad.md) and [identity specification](spec.md). The Owner signs in, manages observer access and revokes sessions. An Observer signs in and reads permitted workspace and project projections. Each command validates current membership even when the browser still displays a stale view.

## 2. Constraints

Map the verified Google issuer and subject to an explicit membership. Email and display name carry no authority. The portal follows its React/HeroUI and Node baseline. Use SQLite for the pilot and a transactional membership update. Runtime workloads, CI and release services retain separate identities and grants. Browser preferences may store locale and a safe return route.

## 3. Context and scope

```mermaid
C4Context
    Person(owner, "Owner", "Manages Olympus workspace access")
    Person(observer, "Observer", "Reads permitted workspace and project evidence")
    System(olympus, "Olympus", "Verifies identity and grants workspace access")
    System_Ext(google, "Google identity provider", "OIDC authentication")
    Rel(owner, olympus, "Signs in and manages membership")
    Rel(observer, olympus, "Signs in and inspects workspace")
    Rel(olympus, google, "Uses verified OAuth/OIDC response")
```

Google authenticates a human identity. Olympus grants workspace access. Domain services validate their own action and resource scope after the workspace policy check.

## 4. Solution strategy

The web frontend uses the existing portal shell with signed-out, authenticated and read-only views. The backend owns callback validation, membership, protected requests and event emission. A verified callback maps an eligible subject to the configured owner or active observer. The atomic first-owner claim uses a unique workspace owner record. Legacy demo identities stay in a separate rehearsal workspace.

## 5. Building block view

```mermaid
C4Container
    Person(owner, "Owner", "Administers workspace access")
    System_Boundary(olympus, "Olympus") {
        Container(ui, "Workspace web UI", "React/HeroUI", "Sign-in, account and session pages")
        Container(api, "Identity and policy API", "Node", "OIDC, membership checks and revocation")
        ContainerDb(db, "Identity, membership and audit store", "SQLite for pilot", "Transactional authority and append-only security events")
    }
    System_Ext(google, "Google identity provider", "OIDC issuer")
    Rel(owner, ui, "Uses")
    Rel(ui, api, "Uses HTTPS sessions and scoped commands")
    Rel(api, db, "Reads current authority and persists decisions")
    Rel(api, google, "Validates provider tokens and exchanges code")
```

[Data model](data-model.md) · [API](contracts/openapi.yaml) · [Security event contract](contracts/events.md)

## 6. Runtime view

```mermaid
sequenceDiagram
    actor User
    participant Web
    participant API as Identity API
    participant Google
    participant Store as Membership and session store
    User->>Web: Open a protected project route
    Web->>API: Begin sign-in from validated return route
    API->>Google: Redirect with state, nonce and PKCE challenge
    Google-->>API: Authorization code or provider denial
    API->>Store: Verify one-time request and resolve verified membership
    alt Explicit active membership or eligible first-owner claim
        API->>Store: Create scoped session and audit outcome
        API-->>Web: Set opaque cookie and redirect to safe route
    else Callback invalid, expired or membership unavailable
        API-->>Web: Present redacted sign-in error with no privileged session
    end
    Web->>API: Call protected project command
    API->>Store: Check session expiry, current membership and scope
    alt Observer, revoked membership or unrelated resource
        API-->>Web: Deny before domain dispatch
    else Scoped authorized command
        API-->>Web: Return domain result after action-specific policy check
    end
```

[Full sequences](sequences.md) distinguish observer viewing, idempotent membership updates, expiry and revocation. Verify one-time state and nonce plus issuer, audience and expiry after exchanging the OIDC code. For a side-effecting operation, pass a fresh membership revision to the domain boundary and reject a stale grant before dispatch.

## 7. Deployment view

The pilot browser reaches the control API over its same-origin TLS ingress. The API has the configured HTTPS OIDC callback and only the outbound access needed for the provider. Store session and membership data on the pilot persistence volume with tested restart and backup behavior. Provision live Google configuration and callback separately from local fixtures; an absent configuration leaves live login unavailable. Stage and verify the additive migration on a disposable database before enabling real identities.

## 8. Crosscutting concepts

Issue an opaque HttpOnly, Secure cookie using the configured SameSite policy. Store its hash, revalidate membership on protected operations and check anti-CSRF and scope before writes. Validate return routes against safe relative workspace paths and prevent redirects to external origins. Security events retain actor, scope, outcome, timestamp and correlation ID. Codes, raw tokens, verifier, session IDs and raw callback payloads stay outside projections and telemetry.

## 9. Architecture decisions

| ADR | Status | Decision |
|---|---|---|
| [0001](adr/0001-bind-google-subjects-to-transactional-workspace-membership.md) | Proposed | Bind verified issuer and subject to transactional workspace membership and centrally revocable sessions. |

## 10. Quality requirements

| When | Then | How to verify |
|---|---|---|
| Two valid first-owner claims race | One privileged workspace owner exists | WI-T01 tests concurrent bootstrap and inspects membership and session counts. |
| An observer or revoked session sends a direct mutation | Zero task, workflow, integration or release writes | WI-T02 and WI-T03 probe route families and check store and dispatch side effects. |
| An identity fault occurs or a privileged action succeeds | Attributable redacted evidence records the result | WI-T05 checks event fields and zero raw token or secret sentinel matches. |

[Named checks and fixture boundaries](test-plan.md)

## 11. Risks and technical debt

| Risk or open question | Owner and gate |
|---|---|
| Provider settings, exact callback, owner identity and revocation cause unverified live behavior | Operator demonstrates actual Google configuration and approved accounts before live test. |
| Session lifetime, recovery and retention policy remain open | Owner confirms timeouts and reviews a recovery and revocation rehearsal before enabling real accounts. |
| Existing demo roles and process-local state may leak into authorization assumptions | Identity implementer proves demo and live memberships stay isolated before the new routes accept live writes. |

[Clarification and hold-point register](clarifications.md)

## 12. Glossary

[Olympus project glossary](../../../CONTEXT.md). An issuer and subject identify one verified external account; a membership grants role and scope within one workspace; a session represents time-bounded local access under current membership.
