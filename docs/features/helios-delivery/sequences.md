# Sequences — Helios delivery

```mermaid
sequenceDiagram
    participant App as Constant Learning staging candidate producer
    participant Git as Helios Git
    participant Act as Helios Actions
    participant K3s as Staging target
    participant O as Olympus
    O->>App: Request candidate at approved non-main SHA
    alt Main, changed ref or unauthorized trigger
        App-->>O: Reject before publication or any deployment dispatch
    else Authorized staging-only build and tests pass
        App->>Git: Candidate source SHA and immutable image digest
    end
    Git->>Act: Desired commit and stage binding
    Act->>App: Read workflow run and verify candidate provenance
    alt Authorized verified staging target
        Act->>K3s: Render pinned source and apply exact digest
        K3s-->>Act: Observed digest, workload generation and rollout outcome
        Act->>K3s: Check isolated HTTP readiness
        Act-->>O: Evidence or explicit rollout/readiness failure
    else Missing binding, permission or provenance
        Act-->>O: Blocked evidence only
    end
```

A repeated desired commit and target returns or reconciles existing evidence before scheduling another apply. A newer revision cannot be inferred by looking up the current branch head.
