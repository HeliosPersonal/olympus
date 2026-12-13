# Task routing by feature

The task ID in each row is scoped to the feature. Resolve the actual local model at assignment. Read the task card before dispatch and follow its repository scope. This routing table is advisory, independent of the `tasks.json` schema. The same task uses its same inputs and acceptance checks in Codex and Claude Code.

| Role | Tier | Default use |
|---|---|---|
| Explorer | Fast | Read-only inventory, source correlation, contract inspection. Start with Haiku or a small Codex model. |
| Test author | Balanced | Write and verify the failing acceptance test. Start with Sonnet or Sol. |
| Implementer | Balanced | Implement the bounded change against the protected acceptance test. Start with Sonnet or Sol. |
| Operator | Balanced | Run safe, scoped readiness checks and authorized fixture exercises. Use independent review for live apply, credentials or identity changes. |
| UX implementer / browser verifier | Balanced / visual fast | Implement with Sonnet or Sol; verify navigation and layouts with Terra where available or a suitable Claude model. |
| Independent reviewer | Judgment | Review authorization, rollout, migrations, scope checks, recovery and release invariants. Choose higher reasoning when the consequence warrants it. |

| Feature | Suggested execution roles | Independent review before enabling the affected path |
|---|---|---|
| [Platform foundation](features/platform-foundation/tasks/tracker.md) | Fast for inventory, balanced for fixture infrastructure, scoped operator for a live cutover | Independently review namespace limits, authority, parity, restore and rollback. |
| [Rust core](features/rust-core/tasks/tracker.md) | Balanced for isolated implementation and tests | Use judgment review for PostgreSQL, recovery, identity and access boundaries. |
| [Agent delivery](features/agent-delivery/tasks/tracker.md) | Independent agents for Developer and QA, balanced for adapter fixtures | Verify tool scope, commit pairing, context isolation, recovery and budget. |
| [Owner channel](features/owner-channel/tasks/tracker.md) | Balanced for gateway and commands | Use judgment review for binding, single-use tokens and the absence of production authority in the bot. |
| [Constant Learning PoC](features/constant-learning-poc/tasks/tracker.md) | Balanced for fixtures, scoped operators for live cards | Independently verify candidate provenance, legacy denial, neighboring-scope denial and rollback authorization. |
| [Portfolio expansion](features/portfolio-expansion/tasks/tracker.md) | Planning-only until each task is verified and promoted | Review project gate policies and scoped access before releasing the task. |

Reserve Judgment tier for review and ambiguous failures. A test failure with a clear cause generally needs a targeted Balanced retry. The person or agent that authored a security-sensitive change does not certify it alone. Record costs per role and test the cheaper choices with the [calibration fixtures](task-execution-contract.md#pilot-calibration).
