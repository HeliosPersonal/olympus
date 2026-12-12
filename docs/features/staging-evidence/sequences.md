# Sequences — staging-evidence

## Runtime and recovery

```mermaid
sequenceDiagram
participant Worker
participant GitHub
participant Store
participant Smoke
participant Telemetry
Worker->>Store: Persist immutable ReleaseTarget and delivery key
Worker->>GitHub: Dispatch or correlate authorized workflow
GitHub-->>Worker: signal or repeated callback
Worker->>GitHub: Read authoritative workflow result
Worker->>Store: Authenticate and match producer, target, commit, image digest and generation
alt Mismatch or missing rollout
  Worker->>Store: Append blocking finding
else Rollout matches
  Worker->>Smoke: Execute the approved versioned project profile
  Smoke-->>Worker: Assertions and evidence ref
  Worker->>Telemetry: Collect bounded samples for the pinned digest and generation
  alt Identity changes or coverage is incomplete
    Worker->>Store: Mark inconclusive or superseded and append finding
  else Candidate remains verified with complete healthy coverage
    Worker->>Store: Store immutable ready verdict and handoff reference
  end
end
```

Covers AC-01 through AC-10 with state and failure cases in [test-plan.md](test-plan.md).
