# Sequences — Workspace identity

## WI-1 — Sign in with an explicit identity

```mermaid
sequenceDiagram
    actor User
    participant Web
    participant Auth as Identity API
    participant Google
    participant Store as Identity store
    User->>Web: Open a scoped protected page
    Web->>Auth: Request login with safe relative return path
    alt OIDC configuration missing or return path unsafe
        Auth-->>Web: Show configured sign-in error or safe workspace fallback
    else Configured request
        Auth->>Store: Store one-time state, nonce and request expiry
        Auth->>Google: Redirect with authorization request and PKCE challenge
        Google-->>Auth: Return authorization code or user denial
        alt Denied, unverified, replayed or expired callback
            Auth-->>Web: No privileged session and actionable error
        else Valid verified issuer and subject
            Auth->>Store: Match approved subject and transact first-owner claim or existing membership
            alt Configured owner or active observer
                Store-->>Auth: Current authorized membership and session issuance
                Auth-->>Web: Secure local session and safe return route
            else Unregistered identity or competing claim cannot establish ownership
                Auth-->>Web: Deny workspace access without changing role
            end
        end
    end
```

## WI-2 — Read, act and revoke within scope

```mermaid
sequenceDiagram
    actor Owner
    actor Observer
    participant API as Workspace policy
    participant Store as Membership and session store
    participant Domain as Project or command boundary
    Observer->>API: Open a permitted workspace projection
    API->>Store: Check session expiry and current membership
    API->>Domain: Resolve requested scope and redacted projection
    Domain-->>Observer: Authorized view or unavailable resource
    Observer->>API: Attempt direct workspace mutation
    API-->>Observer: Deny before domain dispatch without mutating state
    Owner->>API: Assign or revoke observer with request key and expected revision
    API->>Store: Verify active owner membership and append audit with transition
    alt Replay or stale membership revision
        Store-->>Owner: Same outcome for exact replay or current-version conflict
    else Authorized revocation
        Store->>Store: Invalidate affected sessions and advance membership revision
        Store-->>Owner: Revoked outcome
    end
    Observer->>API: Reuse revoked or expired session
    API-->>Observer: Reauthenticate, preserving a safe return path
```

| Acceptance | Branch |
|---|---|
| AC-01, AC-02 | WI-1 verified bootstrap and explicit denial paths, replay and safe return. |
| AC-03, AC-04 | WI-2 membership mutation, authorization, scope and conflict. |
| AC-05, AC-06 | WI-2 revoked access and attributable decisions; WI-1 verifies expiration and safe return. |
