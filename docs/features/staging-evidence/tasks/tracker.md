# Tracker — staging-evidence

| # | Task | Layer | Owner | Estimate | Blocked by | Status | Step |
| --- | --- | --- | --- | --- | --- | --- | --- |
| T1 | [Store a pinned staging delivery and immutable verdict](t1-store-a-pinned-staging-delivery-and-immutable-verdict.md) | migration | Olympus delivery team | S | — | todo | — |
| T2 | [Validate the delivery correlation contract](t2-validate-the-delivery-correlation-contract.md) | ports | Olympus delivery team | S | — | todo | — |
| T3 | [Reconcile GitHub delivery by operation key](t3-reconcile-github-delivery-by-operation-key.md) | infra | Olympus delivery team | S | T1, T2 | todo | — |
| T4 | [Qualify rollout against the candidate digest](t4-qualify-rollout-against-the-candidate-digest.md) | app | Olympus delivery team | S | T3 | todo | — |
| T5 | [Capture synthetic learner smoke evidence](t5-capture-synthetic-learner-smoke-evidence.md) | app | Olympus delivery team | S | T2, T4 | todo | — |
| T6 | [Collect a bounded staging observation window](t6-collect-a-bounded-staging-observation-window.md) | infra | Olympus delivery team | S | T1, T2 | todo | — |
| T7 | [Compute a fail-closed verdict and return findings](t7-compute-a-fail-closed-verdict-and-return-findings.md) | domain | Olympus delivery team | S | T4, T5, T6 | todo | — |
| T8 | [Expose the staging evidence projection](t8-expose-the-staging-evidence-projection.md) | ports | Olympus delivery team | S | T7 | todo | — |
| T9 | [Render delivery evidence and findings in the task inspector](t9-render-delivery-evidence-and-findings-in-the-task-inspector.md) | ui | Olympus delivery team | S | T8 | todo | — |
| T10 | [Verify end-to-end staging with mock and explicit live gates](t10-verify-end-to-end-staging-with-mock-and-explicit-live-gates.md) | tests | Olympus delivery team | S | T8, T9 | todo | — |

**Total:** 10 atomic tasks. Each card is intended to fit within one working day.
