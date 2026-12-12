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
