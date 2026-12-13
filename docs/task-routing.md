# Task routing and models

Every card declares its roles in the `agents` field of its manifest entry and card frontmatter. `node tools/sdd/task-route.js next` and `node tools/sdd/task-route.js <feature> <id>` resolve each role to a concrete model for Claude Code and for Codex. The same card keeps the same inputs and acceptance checks in either client.

## Allowed models

| Tier | Claude Code | Codex | Use |
|---|---|---|---|
| fast | `haiku` | `gpt-6-luna` | Preferred. Inventory, enumerated fixtures, boilerplate, metadata review. |
| balanced | `sonnet` | `gpt-6.1-terra` | Ceiling. Concurrency, persistence, security, recovery, release paths and review of code. |

Opus, Fable, Sol, Astra and any other stronger model are not used for card work. This applies to subagents and to the session that coordinates a card. Set the Claude Code session model to Sonnet or Haiku, and the Codex model to `gpt-6.1-terra` or `gpt-6-luna`, before starting.

## Roles by execution class

| Execution class | Roles in order |
|---|---|
| `fixture-only` | `test_author`, `implementer`, `reviewer` |
| `metadata-only` | `explorer`, `reviewer` |
| `owner-gated-staging`, `owner-gated-production` | `operator` prepares, `reviewer` checks. The owner authorizes and performs live actions. |
| `planning-only` | `planner`, `reviewer`. Never dispatched until promoted. |

## Rules

- The test author and the implementer are separate agents with separate contexts. The implementer never edits the test author's acceptance tests. A disputed test goes back to the test author.
- The reviewer starts in a fresh context with the diff, card, spec section and outputs. Prefer the other client. For a card whose reviewer is `balanced · high`, a second review in the other client replaces the former judgment tier.
- Retry a failed fast role once on the balanced tier. If the balanced tier fails twice on the same acceptance, mark the card `blocked` with the evidence and ask the owner. Never escalate above balanced.
- The person or agent that authored a security-sensitive change does not certify it alone.
- Record the resolved model, effort, attempts and usage for each role in the evidence packet ([task execution contract](task-execution-contract.md)). Use the [calibration fixtures](task-execution-contract.md#pilot-calibration) to move roles from balanced to fast over time.

The resolver's `modelTiers` constant in [task-route.js](../tools/sdd/task-route.js) is the single place to change model identifiers when providers release new versions.
