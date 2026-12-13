# Adopt OpenObserve in Phase 0

Status: Accepted by the product owner on 2026-12-13.

Use OpenObserve as the Helios target for fresh logs, metrics and traces. Keep Alloy during transfer. Do not migrate old Grafana logs. Recreate critical rules and dashboards and retain the prior route configuration for the rollback window. Use temporary parallel ingestion to qualify fresh signals and prevent a paging gap. Deployment mode, storage limits and live authorization are separate decisions grounded in measurement and acceptance.
