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
