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
