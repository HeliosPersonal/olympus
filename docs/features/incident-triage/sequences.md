# Sequences — incident triage

```mermaid
sequenceDiagram
  participant Source as Authorized source
  participant API as Olympus API
  participant DB as Olympus store
  participant Owner
  Source->>API: Submit typed signal with event ID
  alt Invalid, ambiguous scope or changed payload for same ID
    API-->>Source: Reject and preserve existing state
  else Valid signal
    API->>DB: Deduplicate and append scoped observation
    API-->>Source: Acknowledge accepted or replayed receipt
  end
  Owner->>API: Inspect evidence and confirm backlog link
  alt Unverified, stale, unauthorized or wrong project
    API-->>Owner: Block with reason
  else Verified incident
    API->>DB: Link or create one backlog task in transaction
    API-->>Owner: Open the linked task
  end
```

A late signal updates evidence only under the monotonic state rules. A missing observed digest is shown as uncorrelated. The triage flow cannot deploy or change credentials.

## IT-1 — Authenticate signals, deduplicate and corroborate

```mermaid
sequenceDiagram
    participant Source as Typed signal producer
    participant API as Incident intake
    participant DB as Scoped evidence store
    participant Rel as Independent delivery observations
    Source->>API: Submit typed signal identity, producer and explicit project target
    alt Unauthorized source or ambiguous scope
        API-->>Source: Deny ingestion without changing incident state
    else Authorized typed signal
        API->>DB: Scope by stable fingerprint, project, environment and service
        alt Exact replay of authorized event
            DB-->>API: Existing receipt and unchanged observation count
        else Reused event ID with changed payload
            DB-->>API: Reject conflicting identity and preserve prior evidence
        else New valid signal for this scope
            API->>DB: Store allowed fields and monotonic occurrence; retain redacted evidence reference
            API->>Rel: Check independent observed version, target and evidence freshness
            alt Missing digest or stale, mismatched or uncorrelated release evidence
                API->>DB: Store unverified reason without attributing the release as cause
            else Version and scope independently corroborated
                API->>DB: Record verified evidence with observed facts separated from hypotheses
            end
        end
        API-->>Source: Scoped accept, replay or conflict result
    end
    Note over API,DB: Similar signals for different project or environment scopes keep independent findings and links
```

## IT-2 — Inspect a redacted receipt and link one backlog item

```mermaid
sequenceDiagram
    actor Owner
    actor Observer
    participant API as Incident actions API
    participant DB as Incident and backlog store
    Observer->>API: Read an incident within permitted scope
    API-->>Observer: Show approved evidence and unverified reason, redact unsupported or sensitive payload
    Observer->>API: Attempt to create or alter backlog link
    API-->>Observer: Deny write without removing read permission
    Owner->>API: Inspect incident inbox and selected details
    API-->>Owner: Source, project, environment, verified facts and redacted evidence reflecting current scope
    Owner->>API: Confirm eligible backlog action with expected incident revision
    alt Unverified, stale, wrong target or invalid authority
        API-->>Owner: Block with reason, no link or task mutation
    else Current verified scoped evidence
        API->>DB: Resolve initial or replayed action and write at most one linked backlog task
        DB-->>Owner: Stable task with incident and evidence reference
    end
    Note over API,DB: The backlog link does not start execution or authorize deployment
```

| Story | Acceptance | Sequence and branch |
|---|---|---|
| US-01 | AC-01 | IT-1 scoped typed provenance and IT-2 inbox expose the trusted source, project and environment. |
| US-02 | AC-02 | IT-1 denies unauthorized or ambiguous source before state changes. |
| US-03 | AC-03 | IT-1 exact event replay reuses existing receipt and changed payload fails closed. |
| US-04 | AC-04 | IT-1 independent observed version and freshness check produces an explicit unverified result when evidence is missing or disagrees. |
| US-05 | AC-05 | IT-2 repeated owner action resolves one backlog link without a deployment trigger. |
| US-06 | AC-06 | IT-2 observer can read scoped evidence and cannot create or change the link. |
| US-07 | AC-07 | IT-1 stores approved fields and IT-2 redacts sensitive/unsupported data, with unverified reason. |
| US-08 | AC-08 | IT-1 scopes recurrence and replay by project, environment and service, preserving separate findings and links. |
