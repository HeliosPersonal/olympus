# Architecture slice — Rust control plane, PostgreSQL and portal foundations

## Scope

Establish the Rust workspace, independent API and orchestrator processes, PostgreSQL state and queue, authorized portal and recoverable artifact storage with a measured synthetic concurrency target.

[Target architecture](../../ad.md) and [owner decisions](../../architecture-decisions.md) govern storage, identity, access and deployment. This dossier records task boundaries and the proposed verification. Record the detailed implementation contract in its owning design or implementation card.

## Runtime boundaries

- **T1 Bootstrap the Rust workspace and its two process entry points.** One Cargo workspace builds an Axum API and a separate Tokio orchestrator against shared domain interfaces. The API responds without the orchestrator running. The orchestrator starts and shuts down without binding the API port. Keep prototype behavior on existing fixture routes while Rust endpoints are being introduced.
- **T2 Create the PostgreSQL execution schema and verify isolated restore.** Implement a single versioned PostgreSQL model for project, immutable workflow revision, task run, ready step, attempt and append-only execution history, with consistent scope and identity keys. Every execution row carries `project_id`; one installation serves one owner, so there is no workspace key (ARCH-28). An Olympus application role cannot read a neighboring project database. Connection settings bound pool use. Restore an Olympus database backup to a fresh PostgreSQL fixture and verify task, revision and history parity without touching a shared instance.
- **T3 Create and enqueue a pinned run in one transaction.** Starting a versioned task pins project, workflow revision, source revision, role policy, budget, route and the orchestrator's execution-semantics version. Commit the run, history and initial ready steps together. Identical request-key replay returns the original run; conflicting inputs, stale expected revisions and injected transaction failure yield no partial run or stray ready work.
- **T4 Claim ready steps with recoverable fenced leases.** Multiple Tokio orchestrators acquire eligible work using short row-claim transactions. Claims carry an expiring lease and a monotonically increasing fencing value. Heartbeats renew only the current claim. A crashed process leaves work reclaimable and any older attempt is unable to write a terminal result.
- **T5 Commit results and unblock dependent steps atomically.** Record a fenced step receipt, artifact references and history with newly ready dependent steps in one transaction. Each step has one published node kind: `agent`, `llm`, `gate`, `human`, `wait`, `join` or `operation` (ARCH-19). A parallel join advances only after both required role results succeed. A `gate` returns work to an `agent` step only through a declared rework edge, and reaching its iteration limit blocks the run with a finding. Blocked or rejected branches remain visible and emit no release operation. A duplicate completion cannot create duplicate follow-on work.
- **T6 Persist timers, waits, external signals and bounded cancellation.** Persist due timers, classified retries, attempt ceilings, cancellation and pending decisions in PostgreSQL. Record approvals and authenticated producer callbacks in a durable signal inbox keyed by run, step and correlation ID. A signal that arrives before its wait step is reached is consumed when the wait begins, a duplicate is a no-op, and an unknown or foreign correlation is rejected and audited. Approval, callback or timer wakeup resumes a pinned run once. Waiting work releases agent capacity; cancellation cannot erase completed evidence.
- **T7 Authorize Keycloak sessions and enforce the portal boundary.** Verify identity from the configured Keycloak issuer and Olympus client audience, with nonce or state appropriate to the browser flow. Map verified issuer and subject to an explicit Olympus membership. Owner and observer are enforced by the API, cross-project evidence is denied and a human browser session is rejected on machine-only routes. The edge fixture must reject an alternate external origin, and the backend does not trust a forwarded identity solely because the client supplies a header.
- **T8 Seal scoped artifact uploads to the Helios PVC.** The authorized API streams bounded files to a configured local volume and records stable artifact IDs, scoped relationships and checksums in PostgreSQL. Temporary or checksum-mismatching uploads never become readable artifacts. Download checks project and role; neither client-provided paths nor raw storage locations authorize access. Test a coordinated backup and restore of both metadata and files.
- **T9 Prove Azure Blob compatibility without storing PoC artifacts in Azurite.** Use the same artifact contract against the PVC adapter and a test-only Azure Blob implementation backed by Azurite. A fixture copies bytes by stable key, verifies checksums, and switches test reads only once parity passes. A partially copied fixture keeps using the original storage. Azurite is never configured as the durable PoC store.
- **T10 Connect the existing portal task flow to a typed Rust API client.** Keep React, Vite, HeroUI and the approved dark direction. Type only the first task start, task status, attempt and artifact reads required by the slice. The existing screen reads Rust-verified state and displays stale, blocked and denied outcomes without exposing artifact contents to another project or drawing progress from browser timers.
- **T11 Measure 20 active tasks, the shared Job cap and an in-flight upgrade.** Keep 20 concurrent active tasks as a validation target and separately configure runnable capacity. Mix queued, running, parallel and approval-blocked steps. Approval-waiting work consumes no agent slot. Two orchestrator processes respect the shared cap and recover after a restart without duplicating claims. Setting the cap to zero pauses new claims and Job creation without cancelling runs. Replace one orchestrator with a build that raises the execution-semantics version while runs are active: runs pinned to a supported earlier version continue unchanged, and runs pinned to an unsupported version hold with a visible reason. Publish measured queue latency, database connection use and fixture limits without claiming Helios capacity.

## Proposed data and execution conventions

T2 confirms or amends these before the first migration. Each follows a widely used pattern.

| Concern | Convention |
|---|---|
| Identity | The application generates UUIDv7 primary keys. Human-facing numbers, such as a task key, are separate unique columns. |
| Time | Store `timestamptz` in UTC and durations as integer milliseconds. |
| Scope | Every execution row carries `project_id`. One installation serves one owner and has no workspace key (ARCH-28). |
| Node kinds | Store the ARCH-19 kind on each published node and ready step as a closed enum. Rework edges store their iteration limit, and each attempt records its iteration number. |
| Status | Each entity has a closed status enum and one transition table enforced by a single domain module. History rows record the previous and next status, cause and actor. |
| Idempotency | API commands use one request-key table storing scope, key, request hash and response. External side effects use one operation table storing the operation key, expected resource revision and the reserved, dispatched, confirmed, uncertain or failed state. |
| History | Use append-only history with `domain.entity.verb` names and a schema version on each payload. |
| Queue | Claim ready steps with `SELECT … FOR UPDATE SKIP LOCKED`. Each claim increments the step's fencing token, and every result write checks it. |
| Outbox | Write each external effect and notification as an outbox row in the transaction that changes the state. A dispatcher sends it and records the outcome. |
| Semantics version | The orchestrator declares the execution-semantics versions it supports. A run pins one and is never interpreted under another. |
| Dependencies | Use Tokio, Axum, sqlx with its migrations, kube-rs, serde and tracing with OpenTelemetry. Add no workflow-engine or queue crate. |

## Recovery

Reconcile external outcomes by stable identity before retry. Sleep, manual approval and blocked states retain their recorded reason. Old results cannot authorize newer revisions. Only an authorized card can change a live target.

[Test plan](test-plan.md) · [Task graph](tasks/_epic.md)
