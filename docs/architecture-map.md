---
status: current
mode: brownfield
frontend: "React + HeroUI SPA"
updated_at: "2026-12-12"
---

# Architecture map — Olympus

Inspected baseline commits: `Olympus 4e2afff`, `Helios ef6d2b4`, `Constant Learning c4a8f6a`. This map describes the existing prototype. See the [target architecture](ad.md) for the production design.

## Stack

React, HeroUI, Vite, Node.js and versioned SQLite workspace persistence. The current local server is composed by Vite middleware. Node's test runner covers domain and server logic. Playwright exercises the portal. Planned production workers and GitHub delivery adapters live in the feature SADs.

## C4 — system as it is

```mermaid
flowchart LR
  Owner[Owner or observer] --> Portal[Olympus browser portal]
  Portal --> Middleware[Olympus prototype API]
  Middleware --> SQLite[(Local SQLite)]
  Middleware --> Demo[Simulated telemetry and effects]
```

Actual external access checks and Infisical MCP belong to the separately authorized user environment. They do not prove a worker identity.

## Module inventory

| Module | Responsibility | Evidence |
|---|---|---|
| Portal | Workspace navigation, task tracker, execution views and forms | [src/main.jsx](../portal/src/main.jsx), [src/ui/panels.jsx](../portal/src/ui/panels.jsx) |
| Workflow | Graph nodes, environment selection and simulated execution | [src/workflow/engine.js](../portal/src/workflow/engine.js), [targets.js](../portal/src/deployment/targets.js), [src/ui/canvas.jsx](../portal/src/ui/canvas.jsx) |
| API | Demo and Google sessions, roles, workspace revisions and SQLite | [src/server/portal-api.js](../portal/src/server/portal-api.js) |
| Operations | Environment UI, telemetry incidents and demo integrations | [src/ui/operations.jsx](../portal/src/ui/operations.jsx), [src/operations/incidents.js](../portal/src/operations/incidents.js) |
| Delivery repos | Helios manifests and foundation; Constant Learning workload and CI | [Helios](../../infrastructure-helios/terraform/namespaces.tf), [Constant Learning CI](../../constant-learning/.github/workflows/ci-cd.yml) |

## Conventions

Verify the full build and affected tests before declaring changes valid. Keep provider writes out of UI callbacks. Reuse scoped access checks and traceable status projections at the API boundary. See [implementation sequence](implementation-plan.md) for cross-repo ownership and [CONTEXT.md](../CONTEXT.md) for shared terms.

## Datastores

The prototype stores workspace documents with revisions and dedicated signal tables in local SQLite. The [Rust core design](features/rust-core/sad.md) defines PostgreSQL worker and release persistence. The Azure Terraform backend belongs to Helios.

## Frontend / UI foundation

Use existing form, dialog, panel, status tag, route and translation conventions. [UI design system](design-system.md)

## Where things live / closest precedents

For environment configuration, start with [deployment settings](../portal/src/deployment/settings.jsx). For task execution projections, start with the run detail and UI graph in [src/main.jsx](../portal/src/main.jsx). For delivery/incident evidence, start with [src/ui/operations.jsx](../portal/src/ui/operations.jsx).

## Constraints & known tech-debt

Client timers and fixtures currently simulate autonomous progression. Source state and actual external authority must be verified before an implementation task is allowed to perform a real operation.

## Reconciliation with the authored architecture doc

This map describes the local baseline only. Target changes are owned by the seven linked feature designs. [Roadmap](roadmap.md)
