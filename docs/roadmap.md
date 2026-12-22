---
status: living
updated_at: "2026-12-22"
---

# Roadmap — Olympus

## Destination

Develop, release and operate personal projects through one portal, configurable agent workflows and traceable delivery. The [PRD](prd.md), [target architecture](ad.md) and [owner decisions](architecture-decisions.md) define the product. The first proof is Constant Learning with one production target, without a standing staging environment.

## Steps

| Step | Scope | Exit evidence |
|---|---|---|
| 0 | [Platform foundation and OpenObserve](features/platform-foundation/spec.md) | Use the completed Phase 0 inventory, verify delivery boundaries, migrate fresh telemetry and exercise alerts, access denial and rollback. |
| 1 | [Rust API, PostgreSQL and portal integration](features/rust-core/spec.md) | Durable task state and queue, restart and fencing evidence, Keycloak, scoped artifacts and an incrementally typed portal. |
| 2 | [Independent agent execution](features/agent-delivery/spec.md) | Live Claude Code agents, parallel Developer/QA with exact revisions and named tools, and safe recovery and rework. |
| 3 | [Owner decision inbox and Telegram control](features/owner-channel/spec.md) | Portal inbox, bound Telegram owner, bot control of a browser-closed run and portal-only production approval. |
| 4 | [Constant Learning production-only PoC](features/constant-learning-poc/spec.md) | Browser-closed synthetic run first. Then authorized live proof with isolated exact-image smoke, manual approval, observed digest and monitored result. |
| 5 | [Product expansion](features/portfolio-expansion/spec.md) | More projects and configurable routes, workflow publication, onboarding, provisioning, usage views and release operations. |

## Execution path

Use the [serial execution order](implementation-plan.md) and [active registry](implementation-queue.json). Phase 0 and the CI pipeline are done. The Rust architecture package runs before the remaining Rust core cards. PostgreSQL owns state and ready steps. Production deploys and rollbacks require explicit authorization. A project may choose a staging route independently of Constant Learning.

## Open decisions

Proposals in the [open decision list](architecture-decisions.md#open-decisions) stay open where the owner has not accepted them. Resolve each only before the dependent work. Live access, target isolation, recovery evidence, telemetry baselines and resource limits remain verification gates.

## Decisions so far

See [ARCH-01–42](architecture-decisions.md) for the accepted choices. Release 1 ends with the Constant Learning proof plus task intake, the run graph and cost per pull request (ARCH-33). ARCH-42 adds live agents, automatic merge and a minimal live Telegram bot, and defers Codex.

## Shipped

F01–F04 have historical preparation evidence. The existing portal is a prototype. New runtime and live evidence appear in the current package trackers.
