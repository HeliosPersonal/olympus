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

## HD-1 — Readiness and plan before authorization

```mermaid
sequenceDiagram
    actor Operator
    participant Checks as Readiness checks
    participant Meta as Authorized provider metadata
    participant Plan as Terraform plan validation
    Operator->>Checks: Request scoped baseline evidence for Constant Learning
    Checks->>Meta: Check repository, runner, cluster, Infisical and personal Azure identities separately
    Meta-->>Checks: Metadata proof or explicit unavailable result per binding
    Checks-->>Operator: Redacted report without secret values or live changes
    Operator->>Plan: Validate target record and reviewed dedicated namespace plan
    alt Mutable tag, production binding or incomplete staging identity
        Plan-->>Operator: Reject target and do not authorize apply
    else Unexpected shared resource replacement or deletion
        Plan-->>Operator: Reject plan before shared or target write
    else Separate staging target and safe plan
        Plan-->>Operator: Record exact candidate and dedicated binding for explicit authorization
    end
```

## HD-2 — Produce, reconcile and observe the exact staging delivery

```mermaid
sequenceDiagram
    actor Operator
    participant Build as Staging-only candidate workflow
    participant Gate as Helios staging workflow
    participant Target as Isolated staging target
    participant Log as Delivery evidence
    Operator->>Build: Explicit staging producer request for approved source SHA
    alt Main, unknown ref or mismatched authorization
        Build-->>Operator: Deny before publication and queue no production job
    else Authorized non-main build and tests
        Build-->>Gate: Source SHA, immutable digest and producing workflow run ID
    end
    Gate->>Gate: Match artifact and workflow provenance, render exact manifest and serialize by project and target
    alt Missing live permission, reviewed plan, readiness report or isolated binding
        Gate-->>Log: Hold live operation and record the missing proof
    else Duplicate desired commit or lost dispatch response
        Gate-->>Log: Reconcile the existing operation and keep its known result
    else Authorized live staging attempt or isolated fixture
        Gate->>Target: Apply exact digest through verified staging target
        Target-->>Gate: Observed digest, generation and rollout or timeout
        alt Rollout failed, timed out or candidate mismatched
            Gate-->>Log: Run reference, requested and observed digest and explicit failed or unknown outcome
        else Matching verified rollout
            Gate->>Target: Check isolated HTTP readiness for that digest
            alt Healthy HTTP and unchanged digest
                Gate-->>Log: Matching verified rollout and readiness references
            else Unhealthy, timed out or observed identity changed
                Gate-->>Log: Explicit failed or inconclusive readiness for the pinned target
            end
        end
    end
```

| Story | Acceptance | Sequence and branch |
|---|---|---|
| US-01 | AC-01 | HD-1 gathers separate authorized metadata, reports unknowns and performs no live change. |
| US-01 | AC-02 | HD-1 target validation rejects mutable and production bindings. |
| US-01 | AC-03 | HD-1 dedicated namespace plan denies unexpected replacement or deletion before apply. |
| US-01 | AC-04 | HD-2 build validates non-main SHA and records digest and producer run ID. |
| US-01 | AC-05 | HD-2 verifies provenance and renders and serializes the exact target rollout. |
| US-01 | AC-06 | HD-2 persists requested and observed digest, run and rollout including failures and timeouts. |
| US-01 | AC-07 | HD-2 HTTP readiness follows a verified digest and records both success and failure branches. |
| US-01 | AC-08 | HD-1 safe plan and HD-2 live hold and success require explicit staging authorization and isolated endpoint evidence. |
