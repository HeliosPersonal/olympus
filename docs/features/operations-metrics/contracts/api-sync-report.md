# API reconciliation — Operations and usage

| Interface | Contract and state | Acceptance evidence |
|---|---|---|
| Collector observation intake | Collector credential and roster scope are verified separately from user sessions. Accepted events bind source identity, event ID, timestamp and redacted evidence to the project/environment ledger. | AC-01 and AC-03. Replays, mismatched source, untrusted scope and conflicting payloads are explicit. |
| Environment coverage projection | Workspace session read permission, project/environment path and bounded cursor or snapshot time. Scope roster and observation references before rendering. | AC-01–AC-04. Show current evidence, stale coverage and scoped incident or release links. |
| Usage projection | Workspace session and bounded time range. Stable attempt and pricing provenance. Separate billed and estimated currencies and unknown counts. | AC-05 and AC-06. Reconcile accepted corrections and include per-attempt model and role. |

[OpenAPI](openapi.yaml), [events](events.md), [data model](../data-model.md), [test plan](../test-plan.md). The design has no deployed route parity evidence yet.
