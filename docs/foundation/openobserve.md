# Phase 0 — Helios OpenObserve migration

OpenObserve is the selected backend for new Helios telemetry. Run [platform-foundation T4–T9](../features/platform-foundation/tasks/tracker.md) after the scoped target rehearsal. The [OpenObserve decision](openobserve-decision.md) remains authoritative. Its former task manifest is historical.

The tracked Helios setup uses Alloy to send application traces, selected logs and Prometheus metrics to Grafana Cloud. T4 verifies sources, alerts and headroom. T5–T6 render and rehearse. T7 compares approved non-production signals without creating a Constant Learning staging environment. T8 transfers production telemetry and paging after authorization. T9 retires the old route and credentials after the agreed stability and rollback window. [Helios telemetry guide](../../../infrastructure-helios/docs/OBSERVABILITY.md) · [Alloy configuration](../../../infrastructure-helios/terraform/values/alloy-values.yaml)

OpenObserve starts at a recorded new-ingestion cutoff. Old Grafana logs require no export, backfill, archive or history retention. The overlap exists only to compare fresh signals and roll back the configuration if needed. Critical dashboards and alerts are rebuilt and checked before the cutover. [OpenObserve migration reference](https://openobserve.ai/docs/migration/migrate-from-grafana-to-openobserve/)
