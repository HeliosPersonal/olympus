# Tracker — production-promotion

| # | Task | Layer | Owner | Estimate | Blocked by | Status | Step |
|---|---|---|---|---|---|---|---|
| T1 | Model a single-use approval for the exact candidate | domain | Implementer | M | — | todo | — |
| T2 | Persist decisions and reserve a dispatch exactly once | migration | Implementer | M | T1 | todo | — |
| T3 | Expose the manual approval and denial in Olympus | ui | Implementer | M | T2 | todo | — |
| T4 | Gate the Helios production write job | infra | Implementer | M | T2 | todo | — |
| T5 | Close the Constant Learning legacy deployment path | infra | Implementer | M | T4 | todo | — |
| T6 | Observe production and attach an actionable finding | wiring | Implementer | M | T2, T4 | todo | — |
| T7 | Rehearse the controlled production promotion | tests | Test designer | M | T3, T4, T5, T6 | todo | — |
| T8 | Verify the live production handover after approval | tests | Operator | M | T7 | todo | — |

**Total:** 8 tasks. Per-task sizing is a planning estimate; live gates are tracked separately.
