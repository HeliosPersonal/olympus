# Olympus implementation sequence

The [active queue](implementation-queue.json) is the task catalogue for both Codex and Claude Code. Earlier plans are available in Git history. Use the [owner decisions](architecture-decisions.md), [target architecture](ad.md) and [pre-implementation gate](pre-implementation.md) together.

## Start here

The table gives the order and the entry conditions. Current progress is in the [project status](status.md).

| Order | Package | Entry condition and exit evidence |
|---|---|---|
| 1 · Phase 0 | [Platform foundation](features/platform-foundation/tasks/tracker.md) | Reuse completed F01–F04 evidence. Verify current production scope and policy. Finish OpenObserve migration with new data only, alert parity, approved cutover and retirement. |
| 2 · Rust architecture | [Rust architecture](features/rust-architecture/tasks/tracker.md) | Start after platform-foundation/T6. Add executable architecture rules (T1 to T6), then move the code into domain, app, postgres, blobstore, platform and testkit crates behind a shrinking baseline (T7 to T21). Behavior is preserved and the remaining Rust core cards wait for it ([ARCH-39](architecture-decisions.md), [rules](rust-architecture.md)). |
| 2 · CI pipeline | [CI pipeline](features/ci-pipeline/tasks/tracker.md) | Start after Rust architecture T6 (the architecture check exists). Split the CI workflow, make its conventions executable, harden security, improve output and speed, and document owners ([ARCH-40](architecture-decisions.md)). Rust architecture T7 waits for its last card. |
| 3 · PoC core | [Rust core](features/rust-core/tasks/tracker.md) | Start after platform-foundation/T6 and after Rust architecture T21. T15 follows T12. T13 and T14 wait for the owner channel, when every image they build exists ([ARCH-42](architecture-decisions.md)). Build separate Axum API and Tokio orchestrator in one Rust workspace, with shared Helios PostgreSQL state and queue, Keycloak, PVC/Azurite coverage and typed UI connection. Prove 20 active fixture tasks with a separate agent Job cap. |
| 4 · Agent execution | [Agent delivery](features/agent-delivery/tasks/tracker.md) | Start after rust-core T11, T12 and T15. Demonstrate isolated Kubernetes Jobs, the Claude Code adapter, independent Developer and QA, typed tool scope, rework and attributable or explicitly unknown usage. |
| 5 · Owner channel | [Decision inbox and Telegram control](features/owner-channel/tasks/tracker.md) | Complete agent delivery through T10. Derive the portal inbox, bind the owner's Telegram account, steer a browser-closed run from a fake Bot API and link production decisions to the portal. T6 runs after constant-learning-poc T5, which owns the approval page. T8 enables the live bot after constant-learning-poc T17. |
| 6 · First delivery proof | [Constant Learning PoC](features/constant-learning-poc/tasks/tracker.md) | Start after the owner channel and all of Phase 0, including platform-foundation/T9. First pass the browser-closed synthetic run. Prove first-install backup and admission with PoC T18 and T19. Enable live platform boundaries under separate authority. Close old production paths, verify scope and require exact-owner approval for the tested digest. Monitor the release and rehearse rollback without giving remediation agents write authority. Agent-delivery T11 (the GitHub-App-backed release dispatcher) runs after constant-learning-poc T5 and before T15. Agent-delivery T12 to T14 (merge, toolchain and runtime composition) follow it, and T17 runs the first live agent task before T15. |
| 7 · Product expansion | [Portfolio expansion](features/portfolio-expansion/tasks/tracker.md) | Use a new small project with separate staging and production alongside Constant Learning (ARCH-51). Prepare the broader product for promotion after PoC evidence. Review and promote each planning-only card before dispatch, including multi-project routes, staging flows and workflow publishing in Olympus. |
| 8 · Portal parity (ARCH-54) | [Portal parity](features/portal-parity/tasks/tracker.md) | No package prerequisite; this is the current priority. The demo shell and screens run in production on real data. T1 goes first, then the parallel groups in its [specification](features/portal-parity/spec.md). |

Run `node tools/sdd/task-route.js next` for the next card, and follow the loop in [AGENTS.md](../AGENTS.md). [Phase 0 record](foundation/README.md)

## One task at a time

1. Select the first unfinished card with `node tools/sdd/task-route.js next`. A card is dispatchable only when its `ready` flag is true under the [Definition of Ready](definition-of-ready.md); the [readiness audit](readiness-audit.md) records the state. Planning-only and owner-gated cards are never dispatched to an agent. In registry order: A package starts after the cards in its `requires` entry are done, normally the previous package's final card. Only one fixture or metadata card is active across checkouts. A card can also wait for a card of another package through its `deps`.
2. Create the card's [task branch](#branches) from the current `main` and use the [repository resolver](sdd-task-dispatch.md) to pin the owning checkout. The catalogue owner records `in_progress` in the tracker, card and manifest. Separate test author, implementer and independent reviewer where the card calls for them. The worktree follows the routed repo and write scope.
3. Record `blocked` with actual evidence if a prerequisite, approved access or mandatory verification is missing. Resume that card after clearing the blocker. Keep fixture checks separate from live evidence.
4. Mark `done` only after named acceptance, actual build and relevant tests for code changes, and independent review. Link the evidence in the tracker and report skipped gates. Update card and manifest together before assigning the next task.
5. Merge the task through a pull request and delete its branch and worktree immediately afterwards. Check for leftover branches before starting the next card.

## Branches

This rule applies to every card, including metadata and owner-gated ones, and to every repository in the route.

- Each task starts on a new branch named `task/<feature>-<id>`, for example `task/rust-core-t3`, created from the current `main`. Other work uses `<type>/<short-description>`, for example `docs/telegram-control`. Nobody commits directly to `main`.
- A sequential task can use its branch in the routed checkout. A task running in parallel with another uses a linked worktree on its own branch, for example `git worktree add -b task/rust-core-t3 ../olympus-rust-core-t3 main`.
- Merge only through a pull request after independent review and passing checks.
- Right after the merge, delete the remote branch, the worktree and the local branch, then prune remote references. An abandoned task's branch is deleted too, after its outcome is recorded in the tracker.

```sh
git push origin --delete task/rust-core-t3
git worktree remove ../olympus-rust-core-t3
git branch -d task/rust-core-t3
git fetch --prune
```

Before assigning the next card, `git branch -a` and `git worktree list` must show only `main` and branches of active cards. Finish or delete anything else first.

## Shared contracts

| Concept | Authority and boundary |
|---|---|
| Task, workflow revision and ready steps | Olympus PostgreSQL. One short transaction changes state and publishes ready work. Workers use fenced leases and reconcile externally accepted writes. |
| Workflow authoring | Olympus publishes immutable versions in PostgreSQL. A run pins its graph, source, role policy, budget and route. |
| Human and machine access | Google via Helios Keycloak for humans, with Cloudflare Access for browser ingress. Olympus enforces project roles. Machine routes have their own scoped identities. |
| Roles and tools | Developer and QA own separate worktrees. Independent QA evidence binds their exact pair of commits and the analyst criteria revision. External actions use named and scoped tools. |
| Artifact files | Helm deployment uses a Helios PVC for PoC bytes and PostgreSQL for metadata. Azurite is a compatibility fixture. Stable object identity supports later Azure Blob migration. |
| Release | Helios Git owns deployment intent and the only Olympus manifests, and GitHub Actions executes. Olympus merges a verified pull request of a target project, which prepares a candidate and approves nothing. A configured trigger can prepare a candidate. The owner approves the exact verified digest before production. Constant Learning uses disposable exact-image verification and has no standing staging. |
| Post-deployment | Observe the authorized release automatically. New production writes, including rollback, require their own owner decision. |

## Assignment and escalation

Use [task routing](task-routing.md) for role and model guidance and [portable packets](task-execution-contract.md) for evidence. Use the smallest suitable model for routine discovery and stronger analysis for hard recovery or security review. Keep unapproved review proposals separate from the [confirmed architecture](architecture-decisions.md).
