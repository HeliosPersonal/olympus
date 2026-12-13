---
status: Draft
authority: ARCH-01–29
---

# Specification — Rust control plane, PostgreSQL and portal foundations

## 1. Context

Establish the Rust workspace, independent API and orchestrator processes, PostgreSQL state and queue, authorized portal and recoverable artifact storage with a measured synthetic concurrency target.

## 2. Scope

Execute this package through the [active queue](../../implementation-plan.md). The [owner decisions](../../architecture-decisions.md) define the baseline. Earlier dossiers are reference material.

## 3. Boundaries

Live work needs scoped authorization. Retain secret-free evidence. Keep deployment and rollback approval candidate-specific.

## 4. User stories

### US-01

As the Olympus owner, I want to establish the Rust workspace, independent API and orchestrator processes, PostgreSQL state and queue, authorized portal and recoverable artifact storage with a measured synthetic concurrency target so that I can verify the next phase against concrete evidence.

## 5. Acceptance criteria

### AC-01 — Bootstrap the Rust workspace and its two process entry points

One Cargo workspace builds an Axum API and a separate Tokio orchestrator against shared domain interfaces. The API responds without the orchestrator running. The orchestrator starts and shuts down without binding the API port. Keep prototype behavior on existing fixture routes while Rust endpoints are being introduced.

### AC-02 — Create the PostgreSQL execution schema and verify isolated restore

Implement a single versioned PostgreSQL model for project, immutable workflow revision, task run, ready step, attempt and append-only execution history, with consistent scope and identity keys. Every execution row carries `project_id`; one installation serves one owner, so there is no workspace key (ARCH-28). An Olympus application role cannot read a neighboring project database. Connection settings bound pool use. Restore an Olympus database backup to a fresh PostgreSQL fixture and verify task, revision and history parity without touching a shared instance.

### AC-03 — Create and enqueue a pinned run in one transaction

Starting a versioned task pins project, workflow revision, source revision, role policy, budget, route and the orchestrator's execution-semantics version. Commit the run, history and initial ready steps together. Identical request-key replay returns the original run; conflicting inputs, stale expected revisions and injected transaction failure yield no partial run or stray ready work.

### AC-04 — Claim ready steps with recoverable fenced leases

Multiple Tokio orchestrators acquire eligible work using short row-claim transactions. Claims carry an expiring lease and a monotonically increasing fencing value. Heartbeats renew only the current claim. A crashed process leaves work reclaimable and any older attempt is unable to write a terminal result.

### AC-05 — Commit results and unblock dependent steps atomically

Record a fenced step receipt, artifact references and history with newly ready dependent steps in one transaction. Each step has one published node kind: `agent`, `llm`, `gate`, `human`, `wait`, `join` or `operation` (ARCH-19). A parallel join advances only after both required role results succeed. A `gate` returns work to an `agent` step only through a declared rework edge, and reaching its iteration limit blocks the run with a finding. Blocked or rejected branches remain visible and emit no release operation. A duplicate completion cannot create duplicate follow-on work.

### AC-06 — Persist timers, waits, external signals and bounded cancellation

Persist due timers, classified retries, attempt ceilings, cancellation and pending decisions in PostgreSQL. Record approvals and authenticated producer callbacks in a durable signal inbox keyed by run, step and correlation ID. A signal that arrives before its wait step is reached is consumed when the wait begins, a duplicate is a no-op, and an unknown or foreign correlation is rejected and audited. Approval, callback or timer wakeup resumes a pinned run once. Waiting work releases agent capacity; cancellation cannot erase completed evidence.

### AC-07 — Authorize Keycloak sessions and enforce the portal boundary

Verify identity from the configured Keycloak issuer and Olympus client audience, with nonce or state appropriate to the browser flow. Map verified issuer and subject to an explicit Olympus membership. Owner and observer are enforced by the API, cross-project evidence is denied and a human browser session is rejected on machine-only routes. The edge fixture must reject an alternate external origin, and the backend does not trust a forwarded identity solely because the client supplies a header.

### AC-08 — Seal scoped artifact uploads to the Helios PVC

The authorized API streams bounded files to a configured local volume and records stable artifact IDs, scoped relationships and checksums in PostgreSQL. Temporary or checksum-mismatching uploads never become readable artifacts. Download checks project and role; neither client-provided paths nor raw storage locations authorize access. Test a coordinated backup and restore of both metadata and files.

### AC-09 — Prove Azure Blob compatibility without storing PoC artifacts in Azurite

Use the same artifact contract against the PVC adapter and a test-only Azure Blob implementation backed by Azurite. A fixture copies bytes by stable key, verifies checksums, and switches test reads only once parity passes. A partially copied fixture keeps using the original storage. Azurite is never configured as the durable PoC store.

### AC-10 — Connect the existing portal task flow to a typed Rust API client

Keep React, Vite, HeroUI and the approved dark direction. Type only the first task start, task status, attempt and artifact reads required by the slice. The existing screen reads Rust-verified state and displays stale, blocked and denied outcomes without exposing artifact contents to another project or drawing progress from browser timers.

### AC-11 — Measure 20 active tasks, the shared Job cap and an in-flight upgrade

Keep 20 concurrent active tasks as a validation target and separately configure runnable capacity. Mix queued, running, parallel and approval-blocked steps. Approval-waiting work consumes no agent slot. Two orchestrator processes respect the shared cap and recover after a restart without duplicating claims. Setting the cap to zero pauses new claims and Job creation without cancelling runs. Replace one orchestrator with a build that raises the execution-semantics version while runs are active: runs pinned to a supported earlier version continue unchanged, and runs pinned to an unsupported version hold with a visible reason. Publish measured queue latency, database connection use and fixture limits without claiming Helios capacity.

## 6. Verification

Use the [test plan](test-plan.md) and [tracker](tasks/tracker.md).
