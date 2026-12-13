# Verification — OpenObserve migration

| AC | Fixture or environment | Pass evidence |
|---|---|---|
| AC-01 | Read-only inventory and measured baseline | Every required rule and signal maps to a source, scope, window, expected threshold and owner. Capture representative ingest, reserves, estimated storage growth and unresolved gaps. Approve explicit limits before T2. |
| AC-02 | Helm/Terraform render and disposable restore | Pinned image, isolated namespace/access, private ingress, retained data and metadata. Record validation output and restore results. A plan showing unexpected shared changes blocks. |
| AC-03 | Synthetic telemetry and backend fault injection | Known exception, trace ID and metric appear under correct scope. Drop/redrive and restart stay within the approved queue budget. Grafana export continues. Forbidden scope, secret markers and stale data fail. |
| AC-04 | Authorized staging | Compare golden queries and firing/recovery or no-data for each critical rule. Verify scoped read denial, candidate notifications to the test destination and external dead-man check. |
| AC-05 | Authorized production and rollback drill | One authoritative pager per scope through transfer. Test event, recovery, candidate outage and external node-loss heartbeats. Fresh evidence from the restored route works. Unknown samples never authorize a release. |
| AC-06 | Authorized retirement after stability window | Confirm old route and credentials affected by the exact change. Evidence documents cutoff and ownership. No historical logs were copied. |

Report actual build and tests for each changed checkout, plus checks skipped or blocked. Keep live evidence tied to scope, exporter revision and observation time. No storage recovery test against the shared production volume.
