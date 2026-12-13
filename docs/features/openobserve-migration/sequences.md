# Runtime coverage — OpenObserve migration

| Story and acceptance | Runtime or verification branch |
|---|---|
| US-01 · AC-01, AC-02 | T1 measures sources and derives limits. T2 renders and restores the candidate within those limits. A missing baseline or unsafe plan stops the move. |
| US-02 · AC-03, AC-04 | Alloy forks only approved signals. Candidate failure leaves Grafana collecting and paging. The staging comparison tests the candidate's own notification route and scope. |
| US-03 · AC-05, AC-06 | The operator verifies the external heartbeat and switches one approved signal scope at a time. If telemetry or alerts fall outside the approved threshold, restore the previous route and pager. After the agreed stability window, retire old configuration and keys. |

[Runtime diagram](sad.md#6-runtime-and-transfer) · [Verification plan](test-plan.md)
