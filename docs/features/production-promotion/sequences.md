# Sequences — production promotion

```mermaid
sequenceDiagram
    participant Owner
    participant Olympus
    participant CI as Protected Helios workflow
    participant K3s as Production target
    Owner->>Olympus: Approve or reject exact staged candidate
    alt Authorized exact candidate and confirmed target with applicable upstream staging proof
        Olympus->>Olympus: Append decision and reserve promotion operation
        Olympus->>CI: Candidate, desired revision and promotion ID
        CI->>Olympus: Authenticated claim for exact operation
        alt Approval valid for the claimed operation
            Olympus-->>CI: Immutable approved tuple
            CI->>K3s: Apply the exact approved digest
            K3s-->>CI: Observed rollout and digest
            CI-->>Olympus: Redacted rollout and observation evidence
        else Untrusted caller or conflicting/stale claim
            Olympus-->>CI: Deny before protected write
        end
    else Incompatible workflow order, stale candidate, or missing verification
        Olympus-->>Owner: Blocked with evidence or actionable policy diagnostic
    end
```

Before a live run, verify the release protection from an unapproved main push, direct dispatch and workflow retry. Associate ambiguous outcomes with the same promotion ID and reconcile before retrying. Do not infer success from dispatch acceptance or time-window expiry.

## PP-1 — Review a pinned decision and claim it once

```mermaid
sequenceDiagram
    actor Owner
    actor Observer
    participant API as Production decision authority
    participant Store as Decision and dispatch store
    participant CI as Protected Helios workflow
    Owner->>API: Open candidate with proposed production target
    API-->>Owner: Exact digest, source, both target contexts and canonical evidence
    Observer->>API: Attempt to approve from read-only session
    API-->>Observer: Deny and produce no promotion
    Owner->>API: Submit attributable approve or reject decision
    alt Stale evidence, wrong order or production-only with no equivalent proof
        API-->>Owner: Block with policy or freshness reason
    else Authorized explicit rejection
        API->>Store: Append rejection without reserving dispatch
    else Authorized valid approval
        API->>Store: Append decision and reserve at most one operation atomically
        Store-->>API: New or existing operation for repeats or concurrent approvals
        API->>CI: Dispatch or reconcile that existing operation and approved desired revision
        CI->>API: Authenticate caller and claim exact operation before deployment identity
        alt Absent or mismatched approval, changed evidence, wrong caller or conflicting operation
            API-->>CI: Deny before protected write
        else Valid first claim or matching retry for the already-bound operation
            API-->>CI: Immutable exact approval tuple and operation
        end
    end
```

## PP-2 — Rehearse cutover and observe the allowed write

```mermaid
sequenceDiagram
    actor Operator
    participant Legacy as Constant Learning legacy entry points
    participant CI as Protected Helios workflow
    participant Target as Production target or dry fixture
    participant T as Scoped observation
    participant Store as Release and task evidence
    Operator->>Legacy: Exercise main push, direct dispatch and workflow retry cases
    Legacy-->>Store: No production write authorization after transition; record denial proof
    Operator->>CI: Run dry acceptance paths or explicitly authorize live handover after green rehearsal
    alt Dry denial or live prerequisite missing
        CI-->>Store: Record denial or hold without protected write
    else Dry success using an isolated fixture
        CI->>Target: Rehearse exact-digest apply on fixture
        Target-->>Store: Simulated outcome and immutable operation evidence
    else Explicit live handover and valid claim with legacy denial verified
        CI->>Target: Apply exact approved digest
        Target-->>CI: Observed digest, generation and rollout or failure
        CI->>T: Observe target-specific window for same release identity
        alt Rollout or corroborated observation reports failure
            T->>Store: Failed verdict and deduplicated linked finding
        else Missing or stale observation, mismatched digest or unknown rollout
            T->>Store: Inconclusive verdict and linked diagnostic
        else Complete current healthy observation for exact approved digest
            T->>Store: Deployed verdict with verified observation evidence
        end
    end
```

| Story | Acceptance | Sequence and branch |
|---|---|---|
| US-01 | AC-01 | PP-1 exact candidate and evidence review binds a current approval; changed proof, invalid order or production-only without equivalent proof stops it. |
| US-01 | AC-02 | PP-1 append-only decisions and atomic reservation yield at most one operation for repeated approvals. |
| US-01 | AC-03 | PP-1 owner sees exact digest and evidence, can approve or reject, and observer or stale candidate cannot approve. |
| US-01 | AC-04 | PP-1 authenticates the exact protected claim and rejects missing, stale or conflicting authority before writing. |
| US-01 | AC-05 | PP-2 dry-denial coverage verifies main push, direct entry and retries cannot authorize a legacy production write after transition. |
| US-01 | AC-06 | PP-2 links target-specific healthy, failed or inconclusive observation and a deduplicated finding as appropriate. |
| US-01 | AC-07 | PP-2 dry denial records no protected write and dry success preserves the exact digest on a labeled fixture. |
| US-01 | AC-08 | PP-2 explicitly authorized live handover requires green rehearsal and legacy denial, then records exact observed candidate and window. |
