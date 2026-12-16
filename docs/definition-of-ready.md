# Definition of Ready

A card is ready only when a fast-tier agent can execute it without inventing a contract, a threshold or a command. Each criterion below is a yes-or-no check against the card file alone, plus the files it links. The card frontmatter field `ready` records the result: `true` after an independent audit passes, `false` otherwise. `node tools/sdd/task-route.js next` marks a card whose `ready` is `false` with `prepare: true`. The session then completes and audits the card before any implementation starts.

## Criteria for every card

| ID | Criterion | Passes when |
|---|---|---|
| DOR-01 | Objective | `## Objective` states, in one or two sentences, the outcome specific to this card. The package user story alone does not pass. |
| DOR-02 | Context | `## Context` lists the files, modules and decisions to read, with paths that exist now or that an earlier card creates and names. |
| DOR-03 | Prerequisites | `## Prerequisites` names the cards that must be done, and the tools, services, environment variables, repositories and access the work needs, or says there are none. A package's first card has empty `deps`; its cross-package prerequisite is the package's `requires` entry in the [queue](implementation-queue.json). A later card may name a card of another package in `deps` as `<package>/<id>`; the next-task resolver honors it and a test rejects unknown names and cycles. |
| DOR-04 | Contract | `## Contract` defines what this card creates or changes concretely enough that a test author and an implementer working apart produce compatible code. Depending on the card, that means types and signatures, tables with columns and constraints, routes with request and response shapes, events, file names, or manifest objects. |
| DOR-05 | Test cases | `## Test cases` maps every clause of the acceptance criterion to at least one named test or check, with its file. |
| DOR-06 | Thresholds | Every vague word in the acceptance criterion, such as short, bounded, measured, fresh or within limits, has a number or an explicit rule in the card. |
| DOR-07 | Verification | `## Verification` lists exact commands, what a pass looks like, and how a test that needs Docker, PostgreSQL or another service reports a skip. |
| DOR-08 | Scope and size | `files_hint` covers every file the card touches. `## Out of scope` names nearby work the card must not do. The work fits one pull request and one agent session. A larger card lists ordered `## Steps` with a commit after each. |
| DOR-09 | Stop conditions | The card says when to stop and ask the owner, including any live access, credential or ambiguity specific to it. |
| DOR-10 | Roles and traces | `agents` and `traces` are present, and the roles match the execution class in [task routing](task-routing.md). |
| DOR-11 | Consistency | Nothing in the card contradicts the [decision record](architecture-decisions.md), its spec, or a card it depends on. |

## Additional criteria by execution class

| Class | Replaces or adds |
|---|---|
| `metadata-only` | DOR-04 becomes the list of questions to answer and the output document path and format. DOR-05 becomes the evidence each answer needs. |
| `owner-gated-staging`, `owner-gated-production` | DOR-04 becomes the runbook: exact commands, the approval required before each live step, the expected observation and the rollback. The card names what the agent prepares and what only the owner runs. |
| `planning-only` | Not dispatchable. The audit records which criteria are missing so the card can be promoted later. |

## Audit procedure

1. Generate the [task inventory](task-inventory.md) with `node tools/sdd/task-inventory.js > docs/task-inventory.md`.
2. A fast-tier auditor that did not write the card checks each criterion and records pass or fail with a reason.
3. A card that fails is completed by its package author on the balanced tier, then audited again by a fresh fast-tier agent.
4. Set `ready: true` in the card and manifest only after a passing audit. Any later change to the card's acceptance criterion, contract or dependencies resets it to `false`.
