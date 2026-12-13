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
| Helios delivery | T1 explorer; T2–T5 implementer; T6–T7 test author; T8 operator | T3–T6 scoped plan, namespace ownership and digest enforcement, T8 before live apply |
| Project onboarding | T1–T6 implementer; T7 UX implementer; T8 test author | T3–T6 identity, migration rollback, concurrency and role checks |
| Durable execution | T1–T8 implementer; T9 UX implementer; T10 test author | T1–T3 durable mutations, lease fencing and runner contract validation; T4–T8 permissions, side effects and evidence |
| Staging evidence | T1–T8 implementer; T9 UX implementer; T10 test author | T1 migration rollback; T2–T4 evidence correlation and digest; T6–T8 observation, fail-closed verdict and API authorization |
| Production promotion | T1–T2 implementer; T3 UX implementer; T4–T6 implementer; T7 test author; T8 operator | T1–T6 single-use proof, legacy trigger closure and post-release evidence; T8 before any real promotion |
| Project provisioning | T1–T6 implementer; T7 UX implementer; T8 test author; T9 implementer | T3 migration rollback; T4–T6 authorized, idempotent writes and resume; T9 staging handoff |
| Incident triage | T1–T6 implementer; T7 UX implementer; T8 test author | T2 source scope; T3–T6 deduplication, evidence and server authorization |
| Product dossiers W01–W05 | Planning-only. On acceptance, default to the balanced tier for contracts and focused code. Use the fast tier for evidence inventory and visual checks when it passes calibration. | Review auth and session scope, graph/approval invariants, integration grant boundaries, and migration and ledger replay using an independent judgment-tier reviewer. |

Reserve Judgment tier for review and ambiguous failures. A test failure with a clear cause generally needs a targeted Balanced retry. The person or agent that authored a security-sensitive change does not certify it alone. Record costs per role and test the cheaper choices with the [calibration fixtures](task-execution-contract.md#pilot-calibration).
