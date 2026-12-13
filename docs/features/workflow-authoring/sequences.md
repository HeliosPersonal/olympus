# Runtime sequences — Workflow authoring and agent policies

## Draft and validate · AC-01, AC-02, AC-04, AC-06

```mermaid
sequenceDiagram
actor Owner
participant UI as Authoring UI
participant API as Workflow API
participant Validator as Graph and policy validator
Owner->>UI: Edit layout, sockets, targets and models
UI->>API: Save against expected draft revision
alt Unauthorized or wrong project
  API-->>UI: Deny with no mutation or scope disclosure
else Current authorized draft
  API->>Validator: Validate normalized graph and pinned policy catalogue
  Validator-->>API: Return sorted graph, target and role diagnostics
  API-->>UI: Return draft revision and issues
else Revision changed
  API-->>UI: Report conflict and retain local input
end
```

## Publish and run handoff · AC-03, AC-04, AC-05, AC-06

```mermaid
sequenceDiagram
actor Owner
participant API as Publish API
participant Store as Workflow and run state
participant Worker as Scoped execution worker
Owner->>API: Publish exact draft and active revision with request key
API->>Store: Revalidate structural guards and store immutable revision atomically
alt Denied, structural bypass or conflict
  API-->>Owner: Return explicit blocker without activation
else Published with release eligibility or exact replay
  API-->>Owner: Return one revision, release eligibility and audit reference
  Worker->>Store: Load run-pinned revision and verify effective grants and runtime
  alt Missing model or authority
    Worker->>Store: Use approved substitute within budget or block
  else Bound runtime and grants
    Worker->>Store: Record stage using the original pinned revision
  end
end
```
