# Olympus agent instructions

These instructions apply to Codex and Claude Code. Planning documents are in English. Reply to the owner in the language they write in.

## Continue development

When the owner asks to continue development by the tasks, follow this loop. Stop after one card if the owner asked for one.

1. **Sync.** Run `git switch main && git pull --ff-only` and confirm `git status` is clean. `git branch -a` and `git worktree list` may show only `main` and branches of cards that are `in_progress`. Report any other branch and stop until the owner decides.
2. **Pick.** Run `node tools/sdd/task-route.js next`.
   - When `next` is set and `resume` is true, continue that card on its existing branch.
   - When `next` is set and `resume` is false, start that card.
   - When `next` is null, tell the owner which cards wait for them (`waitingForOwner`), which are `blocked` and why, then stop.
   - Never pick an owner-gated or planning-only card yourself.
   - When `next.prepare` is true, the card is not ready. First complete it to the [Definition of Ready](docs/definition-of-ready.md) on the balanced tier, have a fresh fast-tier agent audit it, set `ready: true` in the card and `tasks.json`, and commit that on the task branch before step 7.
   - When `decisionsDue` lists decisions, ask the owner to settle them in the [decision record](docs/architecture-decisions.md#open-decisions) before starting.
3. **Model.** Use only the models in [task routing](docs/task-routing.md): `haiku` or `sonnet` in Claude Code, `gpt-6-luna` or `gpt-6.1-terra` in Codex. Each role uses the model the card lists under Agents.
4. **Branch.** Create `task/<feature>-<id>` from `main` in this repository. When the card routes to another repository, create the same branch from that repository's `main` as well. Use a linked worktree when another card is running in parallel. See the [branch rule](docs/implementation-plan.md#branches).
5. **Route.** Run `node tools/sdd/task-route.js <feature> <id> --base <sha> --checkout <path>` for a fixture card. It must accept the checkout. Read the card, its spec section and the files it links.
6. **Start.** Set the status to `in_progress` in the card frontmatter, the package `tasks.json` and the tracker. Commit with the message `chore: start <feature>/<id>`.
7. **Context.** A fast-tier explorer reads the card's links, the files it names and their neighbours, and writes a `## Context` section in the card: files with line ranges, conventions to follow, test commands and related decisions. Every path must exist at the pinned revision.
8. **Contract.** If the card does not name concrete types, tables, routes, test names and commands, the implementer's tier writes a `## Contract` section in the card within its acceptance criteria, and commits it before tests. It adds no new scope.
9. **RED.** The test author writes the acceptance tests in its own context and commits them as `test: …`. Record the failing command and its output.
10. **GREEN.** The implementer works in a separate context and cannot change the test author's files. `git diff <red-commit> -- <test paths>` must stay empty. A disputed test goes back to the test author.
11. **Verify.** Run every command in the resolver's `verification` list and the card's Definition of Done. Run `cargo xtask check` and report its output. Tests that need Docker or PostgreSQL must run or be reported as skipped with the reason. Never treat a silent skip as a pass.
12. **Review.** The reviewer starts in a fresh context, in the other client when available. Fix findings and rerun the affected checks.
13. **Evidence.** The pull request description is the evidence packet from the [task execution contract](docs/task-execution-contract.md#output-from-either-client). In the same pull request, set the status to `done` in the card, `tasks.json` and the tracker, and put the pull request link and a one-line result in the tracker.
14. **Merge.** Push the branch and open a pull request to `main`. Merge a fixture-only or metadata-only card yourself after the reviewer approves and all checks pass (ARCH-32). Leave to the owner owner-gated cards, pull requests that change protected paths (CI workflows, deployment files, `AGENTS.md`, `CLAUDE.md`, `tools/arch/rules.toml`, `clippy.toml`, `[workspace.lints]` tables, `crates/olympus-xtask/` and `.claude/settings.json`) and any pull request the reviewer marks for the owner. After the merge, delete the remote branch, the worktree and the local branch, then run `git fetch --prune`.

Statuses are `todo`, `in_progress`, `blocked` and `done`. A card moves `todo` → `in_progress` → `done`, or `in_progress` → `blocked` → `in_progress`. Record the blocker and its evidence in the tracker when blocking.

## Architecture rules

- New Rust code follows the placement table in [docs/rust-architecture.md](docs/rust-architecture.md).
- The baseline in `tools/arch/baseline.toml` never grows.
- `tools/arch/rules.toml`, `clippy.toml`, the `[workspace.lints]` tables, `crates/olympus-xtask/` and `.claude/settings.json` are protected like CI files, so the owner merges changes to them (`tools/arch/baseline.toml` may be edited by any card but only to shrink it).
- A card that is not about guardrails never edits the protected ones.

## Execution efficiency

Reuse role contexts for follow-up work when possible; keep the required explorer and independent reviewer in fresh contexts. Group review findings and recheck the affected diff. Run focused checks during work, then every required final command; rerun affected checks after fixes. Preserve full logs outside the agent prompt and provide concise evidence with commands, exit codes, summaries and relevant failure excerpts. When shared five-hour usage is available, record the starting percentage and report a 15-point increase as a budget warning; attribution may be uncertain after resets or other activity. This warning is not an approval gate. Independent review and protected acceptance tests remain mandatory; never weaken tests.

## Stop and ask the owner

- The card is owner-gated or planning-only, or the step needs a live write, a credential or a production action.
- Access or a tool is missing, such as Docker, PostgreSQL, a sibling repository or GitHub authentication.
- The card is ambiguous or contradicts the [decision record](docs/architecture-decisions.md) or its spec.
- The balanced tier failed twice on the same acceptance, or the reviewer found a security problem it cannot resolve.
- The change would leave the card's `files_hint` scope.

## Repository rules

- Never commit directly to `main`. One card per branch and pull request.
- Commit messages follow Conventional Commits without a scope and without AI attribution trailers.
- Never commit `.env` files, secrets or tokens.
- The [decision record](docs/architecture-decisions.md) overrides older text. Glossary terms are in [CONTEXT.md](CONTEXT.md).

## Where things are

| Need | Location |
|---|---|
| Queue and order | [Implementation sequence](docs/implementation-plan.md) and [queue registry](docs/implementation-queue.json) |
| Card routing and models | `node tools/sdd/task-route.js`, [task routing](docs/task-routing.md) and [dispatch guide](docs/sdd-task-dispatch.md) |
| Packages | [Specs, SADs, test plans, cards and trackers](docs/features/) |
| Architecture | [AD](docs/ad.md) and [decision record](docs/architecture-decisions.md) |
| Prototype portal | [portal/](portal/README.md) |
| Rust conventions | [docs/rust-conventions.md](docs/rust-conventions.md) |
