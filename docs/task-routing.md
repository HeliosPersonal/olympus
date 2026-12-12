# Task routing by feature

The task ID in each row is scoped to the feature. Resolve the actual local model at assignment. Read the task card before dispatch and follow its repository scope. This routing table is advisory, independent of the `tasks.json` schema. The same task uses its same inputs and acceptance checks in Codex and Claude Code.

| Role | Tier | Default use |
|---|---|---|
| Explorer | Fast | Read-only inventory, source correlation, contract inspection. Start with Haiku or a small Codex model. |
| Implementer / test author | Balanced | Scoped changes and automated tests. Start with Sonnet or Sol. |
| Operator | Balanced | Run safe, scoped readiness checks and authorized fixture exercises. Use independent review for live apply, credentials or identity changes. |
| UX implementer / browser verifier | Balanced / visual fast | Implement with Sonnet or Sol; verify navigation and layouts with Terra where available or a suitable Claude model. |
| Independent reviewer | Judgment | Review authorization, rollout, migrations, scope checks, recovery and release invariants. Choose higher reasoning when the consequence warrants it. |

| Feature | Suggested execution roles | Independent review before enabling the affected path |
|---|---|---|
| Helios delivery | T1 explorer; T2–T6 implementer; T7 test author; T8 operator | T3–T6 scoped plan, namespace ownership and digest enforcement, T8 before live apply |
| Project onboarding | T1–T6 implementer; T7 UX implementer; T8 test author | T3, T5–T6 identity, concurrency and role checks |
| Durable execution | T1–T8 implementer; T9 UX implementer; T10 test author | T1–T2 durable mutations and lease fencing, T4–T8 permission, side effects and evidence checks |
| Staging evidence | T1–T8 implementer; T9 UX implementer; T10 test author | T2–T4 checked correlation and digest, T7 fail-closed verdict |
| Production promotion | T1–T2 implementer; T3 UX implementer; T4–T6 implementer; T7 test author; T8 operator | T1–T5 single-use proof and legacy trigger closure, T8 before any real promotion |
| Project provisioning | T1–T6 implementer; T7 UX implementer; T8 test author; T9 implementer | T4–T6 authorized, idempotent writes and resume, T9 staging handoff |
| Incident triage | T1–T6 implementer; T7 UX implementer; T8 test author | T2 source scope, T3–T5 deduplication and evidence |

Reserve Judgment tier for review and ambiguous failures. A test failure with a clear cause generally needs a targeted Balanced retry. The person or agent that authored a security-sensitive change does not certify it alone. Record costs per role and test the cheaper choices with the [calibration fixtures](task-execution-contract.md#pilot-calibration).
