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
Worker->>Store: Match desired commit and observed digest
alt Mismatch or missing rollout
  Worker->>Store: Append blocking finding
else Rollout matches
  Worker->>Smoke: Execute synthetic learner script
  Smoke-->>Worker: Assertions and evidence ref
  Worker->>Telemetry: Collect bounded correlated evidence
  Worker->>Store: Store immutable verdict and handoff ref if ready
end
```

Covers AC-01 through AC-10 with state and failure cases in [test-plan.md](test-plan.md).
