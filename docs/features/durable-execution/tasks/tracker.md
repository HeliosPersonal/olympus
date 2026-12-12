# Tracker — durable-execution

| # | Task | Layer | Owner | Estimate | Blocked by | Status | Step |
| --- | --- | --- | --- | --- | --- | --- | --- |
| T1 | [Persist immutable run identity](t1-persist-immutable-run-identity.md) | migration | Olympus delivery team | S | — | todo | — |
| T2 | [Fence claims and recover expired attempts](t2-fence-claims-and-recover-expired-attempts.md) | infra | Olympus delivery team | S | T1 | todo | — |
| T3 | [Normalize the first runner contract with a fake adapter](t3-normalize-the-first-runner-contract-with-a-fake-adapter.md) | ports | Olympus delivery team | S | — | todo | — |
| T4 | [Add a bounded Codex CLI adapter](t4-add-a-bounded-codex-cli-adapter.md) | infra | Olympus delivery team | S | T3 | todo | — |
| T5 | [Add a bounded Claude Code CLI adapter](t5-add-a-bounded-claude-code-cli-adapter.md) | infra | Olympus delivery team | S | T3 | todo | — |
| T6 | [Run the server scheduler and reconcile side effects](t6-run-the-server-scheduler-and-reconcile-side-effects.md) | app | Olympus delivery team | S | T2, T3 | todo | — |
| T7 | [Persist findings, budgets and safe rework decisions](t7-persist-findings-budgets-and-safe-rework-decisions.md) | domain | Olympus delivery team | S | T2, T3 | todo | — |
| T8 | [Expose authenticated start and event projections](t8-expose-authenticated-start-and-event-projections.md) | ports | Olympus delivery team | S | T1, T6, T7 | todo | — |
| T9 | [Render the durable run and decision state](t9-render-the-durable-run-and-decision-state.md) | ui | Olympus delivery team | S | T8 | todo | — |
| T10 | [Gate the pilot with shared fixture and restart tests](t10-gate-the-pilot-with-shared-fixture-and-restart-tests.md) | tests | Olympus delivery team | S | T4, T5, T6, T7, T9 | todo | — |

**Total:** 10 atomic tasks. Each card is intended to fit within one working day.
