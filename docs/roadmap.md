---
status: living
updated_at: "2026-12-12"
---

# Roadmap — Olympus

## Destination

The owner can onboard personal projects and take a backlog task through a durable agent run, evidence-backed delivery to its configured environments, and an explicitly approved production release when selected.

Steps 0–8 establish the initial delivery slice. The [PRD](prd.md), [target architecture](ad.md), [full-product workstreams](product-workstreams.md) and [product acceptance](product-acceptance.md) define the remaining product scope, dossier preparation and release evidence.

## Steps

| # | Step | Source | Size | Status |
|---|---|---|:---:|---|
| 0 | [Prepare repository conventions, refactor platform delivery boundaries and migrate to OpenObserve](foundation/README.md) | [Phase 0](foundation/README.md) | L | in progress |
| 1 | [Prove access and record the Constant Learning delivery baseline without changing shared resources](features/helios-delivery/spec.md) | [Idea brief §6–8](idea-brief.md#6-risks) | M | spec'd |
| 2 | [Deploy and smoke-test Constant Learning on a dedicated staging target declared in Helios](features/helios-delivery/spec.md) | [Idea brief §7](idea-brief.md#7-recommendation) | L | spec'd |
| 3 | [Register Constant Learning from its existing repository and show the verified targets and release triggers](features/project-onboarding/spec.md) | [Idea brief §2, §7](idea-brief.md#2-problem) | M | spec'd |
| 4 | [Run one backlog task with a durable checkpoint and a portable task contract, then compare Codex and Claude Code on the same fixtures](features/durable-execution/spec.md) | [Idea brief §2, §7–8](idea-brief.md#7-recommendation) | L | spec'd |
| 5 | [Verify the task on staging and open its CI, test evidence, spend and findings from a single task view](features/staging-evidence/spec.md) | [Idea brief §2, §7](idea-brief.md#7-recommendation) | L | spec'd |
| 6 | [Approve the exact production version, verify post-release telemetry and return a linked finding when necessary](features/production-promotion/spec.md) | [Idea brief §6–8](idea-brief.md#6-risks) | L | spec'd |
| 7 | [Create and deploy a new project from a starter configuration and a short brief](features/project-provisioning/spec.md) | [Idea brief §2, §7](idea-brief.md#2-problem) | L | spec'd |
| 8 | [Turn a verified incident into an evidence-backed, deduplicated backlog item](features/incident-triage/spec.md) | [Idea brief §2, §7](idea-brief.md#2-problem) | M | spec'd |

## Not yet specified

| Area | What we'd have to learn | Blocks | How it gets sharpened |
|---|---|:---:|---|
| Remediation automation beyond incident triage | Which classes of incident justify a change that the platform can verify and reverse | None in this roadmap | Observe actual pilot incidents before proposing expanded authority |

## Out of scope

- Planning Poker integration and Jira parity were excluded from the current product effort.
- Moving all existing production projects is outside the first live pilot.
- Replacing GitHub Actions with a GitOps controller requires a separate decision.

## Open decisions

| # | Question | Type | Owner | Blocks |
|---|---|:---:|:---:|---|
| D1 | Can a dedicated runner read the personal Azure backend, and which actions require separately scoped impersonation or approval? | research | agent | 2 |
| D2 | What are the verified Infisical staging environment, application secret path, test bot, database and reachable smoke endpoint? | research | agent | 2 |
| D3 | Which rollout paths can deploy production today, and where must the negative approval test run? | research | agent | 6 |
| D4 | Do pilot results justify expanding automatic rework beyond one in-scope, budgeted retry? | grilling | human | Future expansion |
| D5 | Which available model per client passes the same low-risk and implementation fixtures within budget? | prototype | agent | 4 |

## Decisions so far

- Helios owns desired deployment state, GitHub Actions applies it, and Constant Learning is first. [Idea brief §7](idea-brief.md#7-recommendation)
- Projects own their environment inventory and pipeline selection. Production deployment requires manual approval. [Idea brief §7](idea-brief.md#7-recommendation)
- Codex and Claude Code consume the same task contract. Agent roles and model routing remain separate from task semantics. [Idea brief §7–8](idea-brief.md#7-recommendation)

## Dependency graph

```mermaid
flowchart TD
  S0["Portfolio foundation and refactoring"] -->|"Verified ownership and canonical layout"| S1
  S1["Prove access and delivery baseline"] -->|"Verified identities and targets"| S2["Bring up isolated staging"]
  S1 -->|"An observed repository and trigger inventory"| S3["Register Constant Learning"]
  S3 -->|"Task execution needs a registered project"| S4["Run a durable portable task"]
  S2 -->|"End-to-end verification needs a reachable staging target"| S5["Verify the task on staging"]
  S4 -->|"Release evidence needs a durable task and run identity"| S5
  S5 -->|"Production approval needs a verified candidate"| S6["Approve production and observe the release"]
  S5 -->|"Provisioning reuses a proven staging path"| S7["Create an application from a starter"]
  S6 -->|"Link observed regressions to an actual release"| S8["Triage verified incidents into one backlog item"]
```

## Execution path

Follow the [single-task queue and completion rules](implementation-plan.md#one-task-at-a-time). The graph above shows product dependencies.

The [OpenObserve migration](foundation/openobserve.md) belongs to Phase 0. W05 consumes the resulting scoped telemetry coverage and query contracts.

| Wave | Slices | Conflict-safe lanes |
|---|---|---|
| 0 | Prepare portfolio foundation, rehearse compatible refactoring and migrate telemetry | Run F01–F06 followed by OpenObserve T1–T6. Approve remote renames or live changes separately. |
| 1 | Prove access and record the delivery baseline | Run the [read-only discovery cards](agent-tasks.md) in order, then start Helios delivery. |
| 2 | Bring up isolated staging and register Constant Learning | Complete Helios delivery before Olympus project onboarding. Publish actual targets when staging is ready. |
| 3 | Run a durable portable task | Olympus execution and task contract. Use both local clients against shared fixtures. |
| 4 | Verify the task on staging | Exercise the live staging lane and link its evidence in Olympus. This is the first pilot completion checkpoint. |
| 5 | Approve production and create an application from a starter | Sequence these in the initial rollout. Both touch the shared release contract. |
| 6 | Triage verified incidents | Build on release correlation, then observe pilot incident quality before broadening. |

## Shipped

No live roadmap increment shipped. The existing Olympus prototype demonstrates the interface and simulated execution.
