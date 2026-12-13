---
status: Draft
ticket: W03
feature_size: L
target_surfaces: [web-frontend, backend-service]
---
# Software Architecture Document — Workflow authoring and agent policies

## 1. Introduction and goals
Edit a typed workflow visually or with a keyboard. Publish immutable executable and display revisions. Pin ordered target selection and effective model and spending policies without changing historic work. [Specification](spec.md).

## 2. Constraints
[Durable execution](../durable-execution/sad.md) owns run snapshots. [Production promotion](../production-promotion/sad.md) owns the production decision and claim. W04 owns verified target and protection policy. W01 supplies identity and roles. Arbitrary commands, literal cyclic workflows, new model providers and production authorization are outside editor authority.

## 3. Context and scope
```mermaid
C4Context
Person(owner, "Owner and observer")
System(olympus, "Olympus Workflow authoring and agent policies", "Owner commands and read-only scoped projections")
System_Ext(upstream, "Verified project policies and providers")
Rel(owner, olympus, "Edits or reads authorized settings")
Rel(olympus, upstream, "Checks applicable identities, policies and evidence")
```

## 4. Solution strategy
Normalize graph and pinned capability inputs before publication. Use deterministic traversal to validate cycles and joins. Compute guaranteed evidence at a node from required predecessors, interpreting any optional or alternative path as lacking proof unless its own guard dominates that path. Deny release guards that rely on a display label. Each deployment node references one selected environment ID and a required candidate input. Gate policy is typed and bound to that target. Publication with an absent equivalent policy retains an explicit blocked release state. A structural bypass remains invalid. Require the exact policy and decision anew at dispatch. Treat build and proof artifacts as typed stage outputs. Publish only by compare-and-swap on both draft and active revisions. A paid retry must persist usage and enforce the original ceiling.

## 5. Building block view
```mermaid
C4Container
Person(owner, "Owner and observer")
System_Boundary(olympus, "Olympus") {
Container(web, "Project settings and history", "React")
Container(api, "Workflow command and policy API", "Service")
ContainerDb(store, "Revisions and audit records", "SQLite pilot baseline")
}
System_Ext(upstream, "Runtime catalogue, W04 bindings and durable execution")
Rel(owner, web, "Uses authorized controls")
Rel(web, api, "Submits intent and reads scoped projections")
Rel(api, store, "Atomically writes revisions and audit")
Rel(api, upstream, "Validates or reconciles scoped inputs")
```

The data and command boundaries are in the [data model](data-model.md) and [OpenAPI](contracts/openapi.yaml). Existing workflow execution and release workers are external consumers. This dossier introduces no standalone privileged worker.

## 6. Runtime view
```mermaid
sequenceDiagram
actor Owner
participant API as Publish API
participant Store as Workflow and run state
participant Worker as Scoped execution worker
Owner->>API: Publish exact draft and active revision with request key
API->>Store: Revalidate structural guards and store immutable revision atomically
alt Denied, structural bypass or conflict
  API-->>Owner: Return explicit blocker without activation
else Published with release eligibility or exact replay
  API-->>Owner: Return one revision, release eligibility and audit reference
  Worker->>Store: Load run-pinned revision and verify effective grants and runtime
  alt Missing model or authority
    Worker->>Store: Use approved substitute within budget or block
  else Bound runtime and grants
    Worker->>Store: Record stage using the original pinned revision
  end
end
```

[All scenario branches](sequences.md) trace acceptance criteria and failure handling.

## 7. Deployment view
Reuse the project API and web surfaces with a transactionally authoritative store for the initial rollout. Deploy product features only after scoped integration contracts and compatibility fixtures agree. Verify migration and rollback on isolated persistence before enabling new write commands.

## 8. Crosscutting concepts
Authorize each command and projection by project and current role. Persist versioned records and redacted events atomically. Use opaque provider references. Mark missing policy, stale expected revisions and authorization uncertainty before affecting external resources. Integration actions are scoped to the current operation and identity.

## 9. Architecture decisions
| ADR | Status |
|---|---|
| [0001 — Publish pinned workflow revisions](adr/0001-publish-pinned-workflow-revisions.md) | Proposed |

## 10. Quality requirements
For identical graph and policy inputs, sorted issue codes and paths are byte-identical across repeated runs. Publication and audit commit together. Pointer and keyboard workflows operate at 390 px and desktop widths with reduced motion. [Feature test plan](test-plan.md).

## 11. Risks and open questions
| Owner | Gate before implementation or live activation |
|---|---|
| Execution lead | Verify graph limits and equivalent-model calibration before enabling product defaults. Use explicit bounded fixture catalogues in the meantime. |
| Release owner and W04 maintainer | Supply a verified substitute policy before live production-only dispatch. Publication can retain a release-blocked diagnostic. |
| Identity and task workspace leads | Verify role and project membership changes and run lookup compatibility before connecting editor writes to production UI. |

## 12. Glossary
[Workspace glossary](../../../CONTEXT.md) supplies terms. A revision in this dossier is immutable after publication or confirmation. A redacted projection is a role-scoped view and has no command authority.
