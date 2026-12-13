# Clarifications — OpenObserve migration

| Topic | Decision or open item |
|---|---|
| Old Grafana logs | The owner excludes export, backfill, archiving and any retention requirement. Rollback uses saved routing and alert definitions for fresh events. |
| Backend choice and position | OpenObserve is the selected backend. Phase 0 owns the move. Later Olympus work consumes the result. |
| Interface and persistent model | This is an infrastructure migration. It introduces no Olympus UI, public API, event schema or database migration. Record provider query identifiers, time windows and scope mapping for the later adapter in T4. |
| Node budget and storage | Platform owner approves measured ingestion, CPU, RAM, PVC growth and retention thresholds in T1. T2 checks restore with the selected storage class. |
| Paging and rollback window | Platform owner defines authoritative notifications, an external probe, rollback triggers and retention duration for the old route configuration before production approval. |
