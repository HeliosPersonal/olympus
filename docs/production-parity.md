# Production parity plan

The demo portal shows screens that production lacks: they run on mock data in
`portal/src/server/portal-api.js`. ARCH-54 asks for all of them on real data. This plan is
the order of work. It does not replace the cards: each slice is prepared to the
[Definition of Ready](definition-of-ready.md) before code.

The dispatchable cards are the [portal-parity package](features/portal-parity/spec.md); it replaces the card columns below.

## Today in production

- Works: sign in, owner claim, tasks (draft, brief, queue), run view, inbox, Telegram settings, backups.
- Not yet run: agent steps. agent-delivery/T18 removes the production gate; a run still needs a provider account, an execution grant and a published egress allowlist.
- Not running: the intake analyst, so a free-text draft stays "Preparing brief"; the Telegram gateway.
- Missing: an API to create a project, and every demo screen listed below.

## Slices

| # | Slice the owner sees | Backend work | Cards | Size | Owner inputs |
|---|---|---|---|---|---|
| 1 | Usable Tasks page | none | fix on the portal | S | merge, apply |
| 2 | Overview, Board, task detail, project switcher | summary and paging reads | portfolio T2 and a new card for board and switcher | L | merge, apply |
| 3 | The first agent run | isolation proof, admin seeding | agent-delivery T18, PoC T17 | M | Claude subscription token, probe run, approvals |
| 4 | Constant Learning to Deployed | mostly built | PoC T13, T14, T17, T15, T16 | L | GitHub App on Constant Learning, each live approval |
| 5 | Free text becomes a brief | analyst adapter and worker | portfolio T21, T22 | M | provider access |
| 6 | Add, import and switch projects | create and bind API, repository allowlist from the database | portfolio T1, T7 | L | GitHub App per repository |
| 7 | Agents and Access | role profile and member read and publish | portfolio T12, T13 | M | merge, apply |
| 8 | Metrics, Audit, Environments | aggregate, audit list, target reads | portfolio T2, a new audit card | M | merge, apply |
| 9 | Telegram bot | enable the gateway | owner-channel T8 | S | BotFather token and username |
| 10 | Workflow builder and policies | read, validate, publish | portfolio T3, T4 | L | policy decisions |
| 11 | Monitoring and incidents | incident list, collection, triage | portfolio T8 and a new triage card | L | OpenObserve scope and retention |
| 12 | Cluster settings, provisioning, staging, archive | integration registry and provisioning | portfolio T7, T6, T5, T15, T14 | L | new repository and resource names, credentials |
| 13 | Cluster assistant, MCP, portability, exit check | new assistant card | portfolio T11, T9, T10 | L | API key policy |

Task budget editing and agent question and answer have no card; they are written with slice 2.

## Order

Slices 2, 7 and 8 need no agent gate and run one after another from now. Slices 3 and 4 need
the owner's live steps and run alongside them. Cards that share `portal/src` or a migration
never run in parallel.

## Parity walk (portal-parity T16)

Every navigation entry and dialog was compared at 1600x950 between the demo and the built portal
on the fixture core behind the production ingress rules. "Works" means real core data and
actions. A disabled control says why on the screen.

| Screen | Demo control | Production state | Enabled by |
|---|---|---|---|
| Sign in | user and password | Works through the identity provider; no password field | - |
| Overview | tiles, execution flow, task lists | Works; spend is a dash until attempts report cost | - |
| Task board | search, status filter, New task | Works; a `draft` task shows under Backlog | - |
| Task | budget, start, brief, graph, inspector, artifacts, history | Works: budget, edit brief, queue, start, rerun, cancel. Start needs a queued task | - |
| Task | finish step, fail step, ask, auto run | Demo only | never (AC-02) |
| New task | type, brief, priority, budget | Works | - |
| Switch task | search across projects | Works | - |
| Workflow builder | canvas, insert, move, publish | Works; no runtime or model per block, layout is not stored. A long workflow opens on its first six columns | - |
| Agents | runtime, model, instructions | Edits published role profiles. The first revision is published on the server; no release, incident or assistant roles | portfolio T12 |
| Metrics | cost, tokens, time, retries, tables | Works on recorded attempts; unknown stays unknown | - |
| Environments | target tabs, release history, settings | Works: release targets, candidates, observation, rollback link. The deployment order and approval are fixed | - |
| Environments | cluster assistant | Disabled: needs cluster access | T21 |
| Monitoring | incident groups, filters, detail | Lists release incidents with the stored sample counts; only the newest 200, and the screen says so | - |
| Monitoring | auto-triage, triage agent, stack trace | Disabled: needs OpenObserve access | T21 |
| Audit trail | filter, event record | Works; the record has no artifact or initiator | - |
| Projects | cards, New project | Works with name and slug. No description, repository paths or provisioning | portfolio T7 |
| Cluster settings | edit and check connections | Shows configured state only; connections are set on the server | T21 |
| Account | profile, preferences, permissions | Works, plus member management | - |
| Inbox, Tasks, Telegram | same screens in both modes | Works; agent steps and the Telegram bot wait for their owner steps | T18 to T21 |
| Run graph, approval page | same screens in both modes | Works | - |
