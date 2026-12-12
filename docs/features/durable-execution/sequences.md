# Sequences — durable-execution

## Runtime and recovery

```mermaid
sequenceDiagram
participant UI
participant API
participant DB
participant Worker
participant Adapter
UI->>API: Start task with request key and expected workflow revision
API->>DB: Persist pinned run and idempotency key
API-->>UI: Return run identity
Worker->>DB: Claim ready step with lease and operation key
Worker->>Adapter: Execute versioned task or reconcile recorded operation
alt Lost response or expired lease
  Worker->>DB: Recover attempt and checkpoint
  Worker->>Adapter: Reconcile original operation key
  Adapter-->>Worker: Known result or uncertainty
else Result available
  Adapter-->>Worker: Validated result and usage
end
Worker->>DB: Append event, evidence and next state atomically
UI->>API: Reopen and poll by event cursor
```

Covers AC-01 through AC-10 with state and failure cases in [test-plan.md](test-plan.md).
