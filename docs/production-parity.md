# Production parity plan

The demo portal shows screens that production lacks: they run on mock data in
`portal/src/server/portal-api.js`. ARCH-54 asks for all of them on real data. This plan is
the order of work. It does not replace the cards: each slice is prepared to the
[Definition of Ready](definition-of-ready.md) before code.

The dispatchable cards are the [portal-parity package](features/portal-parity/spec.md); it replaces the card columns below.

## Today in production

- Works: sign in, owner claim, tasks (draft, brief, queue), run view, inbox, Telegram settings, backups.
- Blocked by design: every agent step (`CredentialGate`, closed Job ledger) until agent-delivery/T18.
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
