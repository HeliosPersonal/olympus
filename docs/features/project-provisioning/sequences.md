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

## PV-1 — Plan and resume the bounded external work

```mermaid
sequenceDiagram
    actor Owner
    actor Observer
    participant API as Provisioning API
    participant Store as Plan and step store
    participant Repo as Repository provider
    participant Helios as Placement proposal provider
    Owner->>API: Preview or refresh valid brief, starter and intended targets
    API->>Repo: Read candidate repository availability
    API->>Helios: Read proposed namespace and ownership metadata
    alt Name or namespace collision
        API-->>Owner: Report conflict without changing existing resource
    else Names available and current
        API->>Store: Save immutable starter version, private repo and target plan
        API-->>Owner: Display repository and cluster effects without external creation
    end
    Observer->>API: Attempt to confirm owner plan
    API-->>Observer: Deny before dispatch
    Owner->>API: Confirm current plan with operation key
    alt Stale plan, disabled live binding or unauthorized scope
        API-->>Owner: Explicit block; synthetic exercise remains separately labeled and cannot claim live creation
    else Authorized operation or labeled fixture
        API->>Store: Reserve steps and record execution mode
        API->>Repo: Reconcile plan identity or create the private starter repository
        alt Response lost or interruption after provider write
            API->>Repo: Rediscover resource by plan and ownership before considering retry
            alt Ownership proven
                API->>Store: Recover repository reference without another create
            else Conflicting ownership or uncertainty
                API->>Store: Preserve completed work and hold ambiguous step
            end
        end
        Owner->>API: Inspect and retry a recoverable failure
        API->>Store: Resume only incomplete steps using the existing plan
        API->>Helios: Reconcile or publish one desired-state proposal
        API->>Store: Register project and link the placement proposal as pending deployment
        API-->>Owner: Result, completed steps and blocker if any; no live target change from proposal
    end
```

## PV-2 — Verify the existing starter target

```mermaid
sequenceDiagram
    participant API as Provisioning workflow
    participant Store as Run store
    participant Stage as Existing staging evidence service
    participant UI
    API->>Store: Correlate applied staging target, digest and approved smoke profile
    API->>Store: Reserve or reuse one starter task and run for the same plan
    API->>Stage: Evaluate pinned rollout, project smoke and observation for linked run
    alt Canonical ready with matching rollout, smoke and complete observations
        Stage-->>UI: Verified staging for the exact target, run and candidate
    else Mismatched, missing or incomplete evidence
        Stage-->>UI: Pending, blocked or inconclusive with reason
    end
    Note over API,UI: Neither result authorizes a production operation
```

| Story | Acceptance | Sequence and branch |
|---|---|---|
| US-01 | AC-01 | PV-1 preview pins a valid starter version and intended private repository. |
| US-02 | AC-02 | PV-1 collision exposes the owner-safe error and performs no write. |
| US-03 | AC-03 | PV-1 refresh shows repository and cluster effects without creation. |
| US-04 | AC-04 | PV-1 observer confirmation is denied before dispatch. |
| US-05 | AC-05 | PV-1 resumes a lost repository response after proving ownership without another create. |
| US-06 | AC-06 | PV-1 publishes one placement proposal and records pending deployment without live mutation. |
| US-07 | AC-07 | PV-1 retry keeps completed steps and resumes only incomplete ones. |
| US-08 | AC-08 | PV-1 distinguishes unavailable live access from explicitly simulated results. |
| US-09 | AC-09 | PV-2 uses one linked starter task/run and exact canonical staging readiness; production is untouched. |
