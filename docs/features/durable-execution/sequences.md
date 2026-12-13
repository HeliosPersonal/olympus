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

## DE-1 — Start, recover and inspect a run

```mermaid
sequenceDiagram
    actor Owner
    actor Observer
    participant API as Runs API
    participant Repo as Repository resolver
    participant Store as Durable run store
    participant W as Worker
    participant GitHub as Authorized operation
    Owner->>API: Start task with request key and expected workflow revision
    API->>Store: Check authority, request identity and current workflow
    alt First valid request
        API->>Repo: Resolve configured base ref now
        Repo-->>API: Current source SHA, independent of discovery SHA
        API->>Store: Persist immutable revision, SHA and idempotency record
    else Exact replay after workflow edit
        Store-->>API: Return existing run and its original pins
    end
    API-->>Owner: Stable run ID
    Note over Owner,W: Browser closes and the worker continues independently
    W->>Store: Acquire fenced lease, save checkpoint and operation key
    W->>GitHub: Call within authorized capability
    alt Response lost or worker exits
        W->>Store: Replacement worker claims expired lease and reads checkpoint
        Store-->>W: Resume from checkpoint with a new lease token
        W->>GitHub: Reconcile original operation before considering retry
        alt Known outcome
            GitHub-->>W: Existing external result
            W->>Store: Commit recovered outcome with current lease
        else Uncertain outcome
            W->>Store: Record blocker and prohibit duplicate side effect
        end
        W->>Store: Old worker reports late completion with expired token
        Store-->>W: Reject stale write without changing run
    end
    alt Retryable issue and remaining authority and budget
        W->>Store: Append new attempt from checkpoint, preserve prior evidence
    else Exhausted or unauthorized retry
        W->>Store: Record reason and wait for owner
    end
    Observer->>API: Read an authorized run at the last event cursor
    API-->>Observer: Same run, attempts, checkpoint, redacted findings and usage status
    Observer->>API: Start, change or read across unrelated project scope
    API-->>Observer: Deny out-of-scope request or mutation
```

## DE-2 — Portable dispatch and calibration

```mermaid
sequenceDiagram
    participant Gate as Dispatch and calibration gate
    participant C as Codex adapter
    participant A as Claude Code adapter
    participant Run as Contained runner
    participant V as Result validator
    Gate->>C: Discover actual model and capability support
    Gate->>A: Discover actual model and capability support
    alt Missing model or capability with no approved equivalent
        Gate-->>Gate: Block before process start with redacted reason
    else Equivalent supported profile explicitly allowed
        Gate-->>Gate: Record selected fallback and preserve pinned authorization and budget
    end
    loop Same fixture and acceptance for each selected adapter
        Gate->>Run: Verify scoped checkout, isolated home and explicit capabilities
        alt Preflight cannot establish containment
            Run-->>Gate: Deny dispatch before spawning worker
        else Positive control accessible, ambient access denied
            Run->>Run: Prove permitted fixture works and ambient credential, MCP and sibling-path sentinels are inaccessible
            alt Codex profile
                Run->>C: Execute versioned role packet in contained checkout
                C-->>V: Adapter result
            else Claude Code profile
                Run->>A: Execute the same versioned role packet and assertions
                A-->>V: Adapter result
            end
            alt Valid scoped output
                V-->>Gate: Common evidence and available usage records
            else Malformed, path-escaping or oversized output
                V-->>Gate: Fail with redacted diagnostics and no raw payload
            end
        end
    end
    alt Contract, access, recovery or budget check fails
        Gate-->>Gate: Evidence recorded and live profile disabled
    else Both profiles meet recorded acceptance
        Gate-->>Gate: Record model, cost, recovery and acceptance comparison
    end
```

| Story | Acceptance | Sequence and branch |
|---|---|---|
| US-01 | AC-01 | DE-1 first request resolves current source and replay returns original pins. |
| US-02 | AC-02 | DE-1 expired lease resumes at the checkpoint and fences late completion. |
| US-02 | AC-06 | DE-1 lost response reconciles the original operation and holds on uncertainty. |
| US-03 | AC-03 | DE-2 validates evidence and rejects malformed, escaping or oversized output. |
| US-03 | AC-04 | DE-2 Codex path runs the same positive control and negative sentinels with preflight. |
| US-03 | AC-05 | DE-2 Claude Code path runs the same positive control and negative sentinels with preflight. |
| US-03 | AC-10 | DE-2 both profiles report installed models and evidence, with live dispatch disabled on failure. |
| US-04 | AC-07 | DE-1 retry and hold branches preserve attempts, checkpoint, authority and budget. |
| US-05 | AC-08 | DE-1 continues with the browser closed and rejects cross-scope access and observer writes. |
| US-05 | AC-09 | DE-1 resumed cursor read preserves the run and its redacted evidence without another Start. |
