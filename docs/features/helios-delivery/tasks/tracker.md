# Tracker — helios-delivery

| # | Task | Layer | Owner | Estimate | Blocked by | Status | Step |
|---|---|---|---|---|---|---|---|
| T1 | Collect a redacted staging readiness report | docs | Explorer | M | — | todo | — |
| T2 | Validate the Helios target record | infra | Implementer | M | T1 | todo | — |
| T3 | Plan the dedicated staging namespace | infra | Implementer | M | T2 | todo | — |
| T4 | Publish immutable CI candidate outputs | wiring | Implementer | M | — | todo | — |
| T5 | Apply the digest-pinned staging candidate | wiring | Implementer | M | T3, T4 | todo | — |
| T6 | Record requested and observed rollout evidence | tests | Test designer | M | T5 | todo | — |
| T7 | Check staged Constant Learning HTTP readiness | tests | Test designer | M | T6 | todo | — |
| T8 | Prove the isolated live staging cutover | infra | Operator | M | T1, T7 | todo | — |

**Total:** 8 tasks. Per-task sizing is a planning estimate; live gates are tracked separately.
