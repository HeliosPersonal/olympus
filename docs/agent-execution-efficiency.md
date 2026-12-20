# Agent execution efficiency

Use this guide for card work in both Codex and Claude Code. The card, task routing, execution contract, decision record and repository instructions remain authoritative. Do not trade away acceptance criteria, test independence, review or required checks to save tokens.

## Before starting

- Check the routed card, dependencies, scope and stop conditions. Verify the tools and local services named by the card before dispatching work. For a full Rust workspace test run, also check whether its tests require the local Azurite fixture as well as PostgreSQL; record missing prerequisites.
- Give each role a focused packet: objective, pinned revision, owned paths, relevant card sections, exact checks and stop conditions. Link to evidence instead of copying whole documents or logs into every prompt.
- Use the models and role order on the card. Do not create additional agents for routine subtasks that an existing role can handle; the required context explorer and independent reviewer remain separate. The test author and implementer retain separate contexts and ownership.
- When the provider exposes the shared five-hour usage percentage, record the starting value and report a rise of 15 percentage points as a budget warning. This is a monitoring threshold, not an approval gate. A reset or other activity makes attribution uncertain; if the value is unavailable, say so. Follow any actual task budget and retry limits.

## During the card

- Reuse a role's context for follow-up work when possible. Return disputed acceptance tests to their author; never weaken tests or let the implementer edit the protected test snapshot. A failed fast role still follows the escalation rule in [task routing](task-routing.md).
- Run focused checks during RED and GREEN. Before handing over tests, the test author checks their formatting and relevant lint rules as well as recording the intended failure, so mechanical failures do not force avoidable full-suite reruns.
- Ask the reviewer for findings together. Fix them in one pass when practical, then have the reviewer recheck the affected diff and evidence. Keep independent review fresh and retain additional review where the card or routing requires it.
- Keep full command output in a local log, outside agent prompts. Share the command, exit code, result totals and the relevant failure excerpt; avoid passing entire successful logs, duplicate diffs or unrelated files between roles. Record skipped and unavailable checks explicitly.

## Final verification and evidence

- Run every command required by the resolver and card, including the build and relevant tests. Run the required final suite on the final candidate and rerun checks affected by later changes. Do not claim that a component command was run separately just because a wrapper included the same operation.
- Avoid repeating a command when one recorded execution satisfies all places that name that exact command, provided its environment and final revision match. If requirements name both a wrapper and its component commands, run them as written until the contracts are explicitly reconciled. For example, `cargo xtask check` includes fmt, clippy, architecture and tests, but does not include `cargo build --workspace`.
- Start disposable test services only as needed and clean up fixtures created for the run. Record their availability, actual outputs and any first-run failures or retries that matter; never treat an unavailable integration test as a pass.
- In the evidence packet, report role models, attempts and available usage or say it is unavailable. Do not infer the cost of a card from shared quota movement or interpret cumulative cached input tokens as unique context.
