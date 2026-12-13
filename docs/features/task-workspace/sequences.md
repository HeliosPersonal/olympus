# Sequences — Task workspace

## TW-1 — Draft, revise and queue a scoped task

```mermaid
sequenceDiagram
    actor Owner
    actor Observer
    participant UI as Portfolio and intake UI
    participant API as Workspace API
    participant DB as Task revision log
    Owner->>UI: Switch to project by stable project ID
    UI->>API: Read project backlog under current membership
    alt Another project or unavailable scope
        API-->>UI: Scoped unavailable response
    else Authorized project
        API-->>UI: Project, filters and scoped entries
    end
    Owner->>UI: Choose quick, structured or defect intake
    Owner->>API: Save draft or queue validated task with expected revision
    alt Draft save, including incomplete permitted form
        API->>DB: Store mode and draft revision
    else Missing mode fields, stale edit or invalid scope
        API-->>UI: Preserve prior state and show actionable conflict
    else Authorized valid queue or edit
        API->>DB: Append new task revision and business transition
        Note over API,DB: Editing under an active run never changes its pinned revision
    end
    Observer->>API: Attempt direct task command
    API-->>Observer: Deny with no task revision or queue mutation
```

## TW-2 — Start once, inspect and trace evidence

```mermaid
sequenceDiagram
    actor Owner
    participant UI as Task workspace
    participant Run as Durable execution API
    participant API as Evidence projection
    participant Src as Run, release and incident authorities
    Owner->>UI: Select Start on queued task
    UI->>Run: Submit canonical Start with expected task and workflow revisions and request key
    alt First valid request or exact replay
        Run-->>UI: New or same pinned run ID
    else Ineligible, changed scope or different request against active run
        Run-->>UI: Actionable denial or conflict without duplicate launch
    end
    Note over Owner,Run: Browser closes and durable execution continues
    Owner->>API: Reopen stable task and run link
    API->>Src: Resolve project and run pins and scoped evidence refs
    alt Missing, revoked, unrelated or legacy-simulated record
        API-->>Owner: Scoped unavailable or rehearsal label; no live readiness
    else Canonical current evidence and authorized access
        API-->>Owner: Status, run, stage, attempt, artifact, release and incident links
    end
    Owner->>API: Follow back from artifact or release
    API-->>Owner: Re-resolved equivalent task scope or explicit unavailable result
```

| Acceptance | Branch |
|---|---|
| AC-01, AC-02 | TW-1 project switching and scoped denial, three modes, draft and queue validation. |
| AC-03 | TW-1 stale edit and current append preserve pinned run inputs. |
| AC-04 | TW-2 one canonical Start, replay, conflict and continuity despite browser closure. |
| AC-05, AC-06 | TW-2 bidirectional evidence, withheld stale status, explicit rehearsal and blocked states. |
| AC-07 | TW-1 authorization and [screen keyboard interaction](screens.md) apply equal guardrails. |
