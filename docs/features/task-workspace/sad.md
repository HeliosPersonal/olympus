---
status: Draft
target_surfaces: [web-frontend, backend-service]
---

# Architecture — Task workspace and evidence navigation

## 1. Introduction and goals

The workspace lets an Owner find and revise project tasks, start authorized work and understand what happened. An Observer can navigate the same permitted history without mutating state. The workspace composes the [target architecture](../../ad.md) and [workspace specification](spec.md).

## 2. Constraints

[Workspace Identity](../workspace-identity/sad.md) enforces role and workspace and project scope. Durable execution owns Start, checkpoint and run state. Staging and production services own evidence and verdicts. Workspace commands update scoped task state without writing provider or release state. Stable project and task IDs are distinct from environment and Kubernetes namespace bindings.

## 3. Context and scope

```mermaid
C4Context
    Person(owner, "Owner", "Creates and starts backlog tasks")
    Person(observer, "Observer", "Reads evidence and task history")
    System(olympus, "Olympus", "Task workspace and evidence navigation")
    System_Ext(delivery, "Helios evidence producers", "Provide attributable deployment evidence")
    Rel(owner, olympus, "Creates and starts project tasks")
    Rel(observer, olympus, "Inspects scoped task and run evidence")
    Rel(delivery, olympus, "Produces evidence through authenticated intake")
```

The portal projects referenceable task, run and release evidence. Helios produces evidence through its authenticated boundary; the workspace resolves references on read.

## 4. Solution strategy

Use the existing project shell for keyboard-accessible tasks and evidence navigation. Append task revisions with mode-specific validation and an expected revision fence. Continue to call the canonical durable Start endpoint. It must pin the selected task revision alongside workflow and run inputs. Resolve scope and parent relationships on every evidence link and derive workspace status from authoritative states.

## 5. Building block view

```mermaid
C4Container
    Person(owner, "Owner", "Creates and navigates work")
    System_Boundary(olympus, "Olympus") {
        Container(ui, "Task workspace web UI", "React/HeroUI", "Project switcher, intake, backlog and evidence navigation")
        Container(api, "Workspace and task API", "Node", "Project reads, task commands and scoped evidence projection")
        Container(run, "Durable execution", "Worker service", "Immutable run pins and progress")
        ContainerDb(db, "Task revision and links store", "SQLite for pilot", "Stable task data and append-only history")
    }
    Rel(owner, ui, "Uses")
    Rel(ui, api, "Reads and submits revision-aware commands")
    Rel(api, db, "Persists task changes and reads scoped projections")
    Rel(ui, api, "Calls canonical Start on the protected API")
    Rel(api, run, "Reserves one pinned run")
    Rel(run, db, "Reads selected task revision for pinning")
```

[Data and lifecycle model](data-model.md) · [Workspace API](contracts/openapi.yaml) · [Workspace events](contracts/events.md)

## 6. Runtime view

```mermaid
sequenceDiagram
    actor Owner
    participant UI as Task workspace
    participant API as Workspace API
    participant DB as Task revision log
    participant Run as Durable execution
    Owner->>UI: Edit and queue a scoped task
    UI->>API: Submit mode payload and expected revision
    alt Stale revision, invalid mode or wrong scope
        API-->>UI: Reject and preserve preceding revision
    else Eligible owner request
        API->>DB: Append validated revision and queue transition
        UI->>API: Start current task with expected revision and request key
        API->>Run: Authorize canonical Start for pinned task and workflow revisions
        alt First valid request or exact replay
            Run-->>UI: Return the new or existing run ID
        else Conflict, ineligible state or changed authorization
            Run-->>UI: Explain blocked start without creating more work
        end
    end
    Note over Owner,Run: Closing the browser leaves the pinned run active
    Owner->>API: Reopen a task or evidence link
    API-->>Owner: Return current scoped projection, rehearsal label or unavailable state
```

[Full sequences](sequences.md) expand the intake variants, read-only roles, reverse evidence links and blocked outcomes. Later task edits append revisions without changing an accepted run. One transaction fences expected task revision and request identity when queueing a work item. Replay and delayed evidence are attributed to the same pinned context.

## 7. Deployment view

Serve the workspace UI and API under the authorized Olympus ingress. The pilot uses additive SQLite tables on the workspace persistence volume. Durable workers continue independently of browsers. Stage migrations apply and roll back on representative empty and legacy database fixtures. Archive pre-existing simulated history separately and retain its stable identifiers. Prove sample archived lookup and malformed-link repair or denial before triggering any real migration.

## 8. Crosscutting concepts

Backlog, drafts and scoped links require server-side project authorization. Missing, revoked and unrelated artifacts produce an unavailable response. Durable outcomes and release labels are derived as projections; only canonical current evidence permits a Ready label. Store redacted references and keep simulated activity labeled and outside release decisions. Display keyboard navigation, focused conflict recovery and reduced-motion state changes through the portal shell. [UX flows](ux-flows.md) · [Screens](screens.md)

## 9. Architecture decisions

| ADR | Status | Decision |
|---|---|---|
| [0001](adr/0001-separate-editable-task-revisions-from-run-snapshots.md) | Proposed | Separate editable task revisions from the immutable inputs of a canonical durable run. |

## 10. Quality requirements

| When | Then | How to verify |
|---|---|---|
| The owner starts a task with the same request key twice and later edits it | One run persists with its original task revision | TW-T03 checks run ID, pins and operation count under replay and edit. |
| An unrelated actor requests a task's evidence or an artifact is revoked | No unrelated metadata or stale readiness is displayed | TW-T01 and TW-T04 probe copied deep links and replaced evidence. |
| The owner creates a draft at narrow and desktop sizes and the observer follows the same links | Three modes work from keyboard and observer writes remain denied | TW-T02 and TW-T05 validate same-scope authoring and zero denied path mutations. |
| Rehearsal data is imported during migration rehearsal | No simulated evidence sets a live Ready or Completed status | TW-T06 compares stable reference samples and live projection results before and after the migration. |

[Named checks and evidence limits](test-plan.md)

## 11. Risks and technical debt

| Risk or open question | Owner and gate |
|---|---|
| Existing Start contract pins workflow revision but lacks an agreed task revision field | Workspace and execution owners agree the additive request/response field and transactional concurrency test before wiring Start. |
| Existing demo links and states may be inconsistent under the new scoped model | Workspace owner rehearses additive archive, compatibility links and rollback before any persistent production-sector migration. |
| Task and evidence input limits and support for old links need real use data | Product owner sets supported limits after fixture assessment and before a real migration or default link redirect. |

[Clarification and hold-point register](clarifications.md)

## 12. Glossary

[Olympus project glossary](../../../CONTEXT.md). A task revision identifies one immutable authoring input. A run snapshot records the exact task, workflow and target pins. A rehearsal record preserves simulation history without live operational authority.
