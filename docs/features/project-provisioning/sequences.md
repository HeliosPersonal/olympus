# Sequences — starter project provisioning

```mermaid
sequenceDiagram
  participant Owner
  participant API as Olympus API
  participant Repo as Repository provider
  participant CI as Helios and staging evidence
  Owner->>API: Preview pinned starter and target names
  API-->>Owner: Immutable plan, evidence and expected effects
  Owner->>API: Confirm authorized current plan
  alt Stale plan, collision or missing permission
    API-->>Owner: No new external action
  else Current authorized plan
    API->>Repo: Reconcile or create private repository
    API->>Repo: Reconcile or publish Helios proposal
    API-->>Owner: Resume point or registered project
    API->>CI: Handoff approved starter run and digest
    CI-->>API: Correlated rollout, smoke and observation verdict
    API-->>Owner: Ready only for canonical ready verdict
  end
```

An ambiguous provider response blocks the next write until reconciliation proves the existing intent and resource. Registration and staging verification are separately displayed. Production is outside this flow.
