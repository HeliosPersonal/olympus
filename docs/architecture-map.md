---
status: current
mode: brownfield
frontend: "React + HeroUI SPA"
updated_at: "2026-12-26"
---

# Architecture map — Olympus

This map describes the code at `main`. The [target architecture](ad.md) describes the intended production design, and the [project status](status.md) says what is deployed (nothing of Olympus yet) and what is not wired.

## Stack

Rust (Axum, Tokio, `sqlx`) with PostgreSQL for state and the ready-step queue, and a file volume for artifacts. React, Vite and HeroUI portal with incremental TypeScript. The older Node prototype with SQLite still serves the demo screens of the portal.

## C4 — system as it is

```mermaid
flowchart LR
  Owner[Owner or observer] --> Portal[Portal, Vite dev server]
  Portal -->|/api/v1 proxy| Api[olympus-api]
  Portal --> Node[Node prototype API] --> SQLite[(Local SQLite, demo data)]
  Api --> PG[(PostgreSQL)]
  Api --> Files[(Artifact files)]
  Orchestrator[olympus-orchestrator] --> PG
  Orchestrator --> Ext[GitHub, OpenObserve]
  Bot[olympus-telegram] --> Api
  Bot --> Telegram[Telegram Bot API]
  Runner[olympus-runner in an agent Job] --> Api
  Migrate[olympus-migrate] --> PG
```

The arrows to agent Jobs are not live: the orchestrator does not yet create them (agent-delivery/T14). `olympus-telegram` is a binary of `olympus-runner`. No external service has been exercised live by Olympus.

## Module inventory

| Module | Responsibility | Evidence |
|---|---|---|
| Rust backend | API, orchestrator, runner, migration and the libraries below | [crates](../crates/) |
| Schema | Versioned PostgreSQL migrations | [migrations](../migrations/) |
| Images | Six images published to GHCR | [images.json](../deploy/release/images.json) |
| Portal, Rust-backed screens | Task intake, run graph, decision inbox, approval, Telegram account, metrics | [src/api](../portal/src/api/client.ts), [src/ui](../portal/src/ui/task-intake.tsx) |
| Portal, prototype screens | Workspace navigation, simulated workflow, operations and demo integrations | [src/main.jsx](../portal/src/main.jsx), [src/server/portal-api.js](../portal/src/server/portal-api.js) |
| Delivery repos | Helios manifests and release workflow; Constant Learning workload and CI | [Helios](../../infrastructure-helios/terraform/namespaces.tf), [Constant Learning CI](../../constant-learning/.github/workflows/ci-cd.yml) |

## Rust workspace crate map

Dependencies point inward; the [Rust architecture rules](rust-architecture.md) hold the allow-lists and the placement table.

| Crate | Responsibility | Workspace dependencies |
|---|---|---|
| [olympus-domain](../crates/olympus-domain/) | Pure types and rules | none |
| [olympus-app](../crates/olympus-app/) | Use cases and port traits | domain |
| [olympus-postgres](../crates/olympus-postgres/) | PostgreSQL adapters, SQL and migrations | domain, app |
| [olympus-blobstore](../crates/olympus-blobstore/) | Artifact byte stores | domain, app |
| [olympus-integrations](../crates/olympus-integrations/) | Adapters to external programs and services | domain, app |
| [olympus-platform](../crates/olympus-platform/) | Telemetry, shutdown, settings and the system clock | domain |
| [olympus-migrate](../crates/olympus-migrate/) | Schema migration binary with the backup gate and advisory lock | domain, platform, postgres |
| [olympus-testkit](../crates/olympus-testkit/) | Test-only harness and fixtures (dev-dependency) | domain, app, postgres, blobstore |
| [olympus-api](../crates/olympus-api/) | HTTP process | domain, app, platform; postgres and blobstore in the composition root |
| [olympus-orchestrator](../crates/olympus-orchestrator/) | Scheduler and dispatch process | domain, app, platform; postgres in the composition root |
| [olympus-runner](../crates/olympus-runner/) | Agent Job entrypoint | domain, app, platform; integrations in the composition root |
| [olympus-xtask](../crates/olympus-xtask/) | `cargo xtask` developer commands | none |

## Conventions

Verify the full build and affected tests before declaring changes valid. Keep provider writes out of UI callbacks. Reuse scoped access checks and traceable status projections at the API boundary. See [implementation sequence](implementation-plan.md) for cross-repo ownership and [CONTEXT.md](../CONTEXT.md) for shared terms.

## Datastores

The Rust backend stores execution, delivery, release and owner-channel state in PostgreSQL ([Rust core design](features/rust-core/sad.md)). The prototype screens keep demo workspace documents in local SQLite. The Azure Terraform backend belongs to Helios.

## Frontend / UI foundation

Use existing form, dialog, panel, status tag, route and translation conventions. [UI design system](design-system.md)

## Where things live / closest precedents

For environment configuration, start with [deployment settings](../portal/src/deployment/settings.jsx). For task execution projections, start with the run detail and UI graph in [src/main.jsx](../portal/src/main.jsx). For delivery/incident evidence, start with [src/ui/operations.jsx](../portal/src/ui/operations.jsx).

## Constraints & known tech-debt

Client timers and fixtures simulate progression on the prototype screens. The delivery runtime is not composed in the binaries yet. Source state and actual external authority must be verified before an implementation task is allowed to perform a real operation.

## Reconciliation with the authored architecture doc

Target changes are owned by the feature designs under [features](features/). [Roadmap](roadmap.md)
