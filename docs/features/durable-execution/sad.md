---
status: "Draft"
owner: "Olympus delivery lead"
reviewers: ["Independent reviewer"]
updated_at: "2026-12-12"
feature_size: "L"
target_surfaces: ["backend-service", "web-frontend", "worker"]
---

# Software Architecture Document — durable-execution

## 1. Introduction and goals

Provide a restart-safe task runner while keeping the existing React/HeroUI backlog and audit entry points.

## 2. Constraints

The browser is an observer. The worker uses named actions behind capability gates. Node 24 and SQLite already back the prototype. Local CLI capability discovery is allowed with benign fixtures.

## 3. Context and scope

UI sends scoped API commands; a server worker claims persisted work; Codex and Claude Code execute the same versioned task payload and emit the same bounded result. Github writes pass through a separate action port. GitHub Actions owns delivery.


```mermaid
C4Context
  Person(operator, "Owner and observer")
  System(feature, "Durable Execution", "Owns the feature-specific policy and durable evidence")
  System_Ext(provider, "Local Git and scoped action gateway")
  Rel(operator, feature, "Requests work or inspects evidence")
  Rel(feature, provider, "Uses a verified trust boundary")
```

```mermaid
C4Container
  Person(owner, "Owner and observer")
  System_Boundary(olympus, "Olympus") {
    Container(ui, "Task view", "React")
    Container(api, "Execution API", "Node")
    Container(worker, "Scheduler and isolated adapter", "Worker")
    ContainerDb(db, "Execution records", "SQLite")
  }
  System_Ext(actions, "Scoped Git action gateway")
  Rel(owner, ui, "Starts or inspects a run")
  Rel(ui, api, "Requests commands and projections")
  Rel(api, db, "Persists snapshots and authorization")
  Rel(worker, db, "Claims work and stores evidence")
  Rel(worker, actions, "Requests approved side effects")
```

## 4. Solution strategy

Use a separate SQLite execution schema with a transactionally updated run, step, attempt and append-only event table. Add a worker composition entry point outside Vite and retain fixture mode for legacy prototype workspaces. Use a typed JSON contract validated at the boundary, a persisted lease, and reconciliation before retry after unknown outcomes.

## 5. Building block view

The API authorizes and exposes projections. The repository owns transactions and leases. The scheduler derives ready steps and dispatches a named adapter. A result validator and artifact repository enforce contract boundaries. The frontend consumes persisted events through cursor polling.

## 6. Runtime view

Start validates actor, idempotency key and configuration revision. For a new key, resolve the configured base ref to a fresh baseSourceSha, independent of discoverySha. Snapshot it with task fields, workflowRevision, runtime bindings and targets. Replays return the original snapshot. A worker commits a claim and operation key before execution. Reconcile results after a restart. Missing evidence, exhausted budgets and unknown side effects block. Duplicate completions reuse the attempt correlation.

## 7. Deployment view

Run API and one worker with shared local SQLite storage for the pilot. Agent workers use a dedicated checkout pinned to task and source SHA. Launch provider CLIs via argument arrays behind a verified operating-system isolation boundary. The worker receives a task checkout, disposable home, explicit config and an allowlisted environment. Do not mount ambient configuration, credential stores or unrelated repositories. Block dispatch when the isolation check cannot pass. Read-only synthetic adapters remain available. Bind project-scoped credentials only to the API/action port.

## 8. Crosscutting concepts

RunId is workspace-scoped. The task contract declares role, tier and expected outputs. An adapter maps tiers to available models at preflight. Structured telemetry redacts output before persistence and distinguishes billed, estimated and unknown spend. Bounded rework retains run ID and appends a numbered attempt plus checkpoint ref.

## 9. Architecture decisions

See ADR 0001. The accepted implementation baseline retains SQLite. Switch storage only if measured workload or deployment topology requires it.

## 10. Quality requirements

Reject malformed results, path escape, stale leases and stale config on write. Browser reload or disconnect does not affect execution. Test restart, duplicate request and timeout with injected fault hooks.

## 11. Risks and technical debt

CLI schemas and pricing vary by version. Capability-check both clients before enabling live runs. A GitHub action whose outcome cannot be reconciled is blocked for owner review. Keep Vite simulation segregated from execution mode.

## 12. Glossary

A run is a pinned execution of one task. An attempt is one execution of a step. A lease is a bounded claim over an attempt. A checkpoint is durable, redacted restart evidence.

Working inputs: [Data model](data-model.md) · [Versioned contract](contracts/interface.md) · [OpenAPI](contracts/openapi.yaml) · [Sequences](sequences.md) · [UI flows](ux-flows.md) · [Screens](screens.md)
