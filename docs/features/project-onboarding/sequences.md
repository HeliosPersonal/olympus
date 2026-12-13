# Sequences — project onboarding

```mermaid
sequenceDiagram
  participant Owner
  participant API as Olympus API
  participant Git as Repository provider
  participant DB as Workspace store
  Owner->>API: Preview owner, repository and optional branch
  API->>Git: Read authorized repository and resolve canonical branch
  alt Unknown or unauthorized repository or missing branch
    API-->>Owner: Blocked with scoped cause
  else Evidence resolved
    Git-->>API: Provider ID, baseRef, discoverySha and source files
    API->>DB: Save expiring review snapshot
    API-->>Owner: Show environment evidence and conflicts
  end
  Owner->>API: Confirm reviewed preview and bindings
  alt Stale state, conflicting binding or unauthorized owner
    API-->>Owner: Reject; leave prior registration intact
  else Authorized current preview
    API->>DB: Commit registration and audit once
    API-->>Owner: Project and current revision
  end
```

Discovery, review and confirmation are synchronous operations. Rescan creates a new review. A starting run independently resolves the confirmed branch and never reuses a stale discovery SHA.

## ON-1 — Preview, review and refresh a registration

```mermaid
sequenceDiagram
    actor Owner
    actor Observer
    participant API as Onboarding API
    participant Git as Repository provider
    participant DB as Workspace store
    Observer->>API: Open allowed portfolio read view
    API-->>Observer: Saved project and redacted bindings
    Observer->>API: Attempt discovery or confirmation
    API-->>Observer: Deny before provider request or registration
    Owner->>API: Discover repository or rescan an existing registration
    API->>DB: Read current confirmed bindings and registration revision
    API->>Git: Resolve canonical provider ID, branch and discovery SHA
    alt Provider temporarily unavailable
        API-->>Owner: Retryable error with saved project still available
    else Repository and supported source files resolved
        API->>DB: Save expiring review with detected triggers, files and unknown bindings
        API-->>Owner: Pinned review and provenance, previous bindings shown separately on rescan
    end
    Owner->>API: Return to saved review
    alt Review current
        API-->>Owner: Same pins, values and unresolved findings
    else Review expired or replaced
        API-->>Owner: Review unavailable, reopen current preview or rescan
    end
    Owner->>API: Confirm selected environment and namespace bindings
    alt Duplicate environment, invalid namespace or stale review
        API-->>Owner: Specific rejection; previous project and bindings unchanged
    else Valid, current review
        API->>DB: Idempotent registration by provider identity and expected revision
        alt Replay or a concurrent identical registration already committed
            DB-->>API: Single existing project and current registration result
        else First valid confirmation
            DB-->>API: Commit confirmed bindings, revision and audit once
        end
        API-->>Owner: Project and current revision
    end
```

| Story | Acceptance | Sequence and branch |
|---|---|---|
| US-01 | AC-01 | ON-1 resolves the canonical provider identity, branch and discovery SHA. |
| US-02 | AC-02 | ON-1 detected triggers carry source files and unresolved bindings are explicit. |
| US-03 | AC-03 | ON-1 invalid or duplicate bindings preserve the confirmed configuration. |
| US-04 | AC-04 | ON-1 reopens the same snapshot until expiry or replacement. |
| US-05 | AC-05 | ON-1 first confirmation and concurrent replay resolve to one provider-backed project. |
| US-06 | AC-06 | ON-1 observer read is allowed and discovery or confirmation is denied. |
| US-07 | AC-07 | ON-1 rescan compares confirmed and detected values pending confirmation. |
| US-08 | AC-08 | ON-1 provider outage exposes a retry without changing prior records. |
