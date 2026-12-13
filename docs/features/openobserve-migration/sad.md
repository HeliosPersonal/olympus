# Architecture — OpenObserve migration

## 1. Goals

Deliver measured, reversible signal migration as a Helios foundation dependency before the Constant Learning pilot. Preserve enough evidence to diagnose and verify a release.

## 2. Constraints

Single-node K3s. Keep app OTLP endpoints and collector ownership. Storage, resource limits and warning thresholds require baseline evidence.

## 3. Context

```mermaid
C4Context
    Person(op, "Helios operator")
    System(obs, "Helios observability")
    System_Ext(cloud, "Grafana Cloud")
    System_Ext(olympus, "Olympus")
    Rel(op, obs, "Investigates and owns routing")
    Rel(obs, cloud, "Keeps overlap and fallback")
    Rel(olympus, obs, "Consumes scoped evidence later")
```

## 4. Strategy

Use temporary fan-out. Preserve source-specific fields, project/environment/service identity, event time and trace correlation. Establish a new-data watermark for each scope. Retain the old route configuration through rollback, with no Grafana log backfill.

## 5. Building blocks

```mermaid
C4Container
    System_Boundary(helios, "Helios") {
      Container(alloy, "Alloy", "Collector")
      Container(oo, "OpenObserve", "Telemetry store and query")
    }
    System_Ext(grafana, "Grafana Cloud")
    System_Ext(watch, "External heartbeat and notification destination")
    Rel(alloy, oo, "Sends staging signals, then authorized production batches")
    Rel(alloy, grafana, "Continues delivery during overlap")
    Rel(watch, oo, "Checks reachability from outside Helios")
```

Use independent exporter queues and bounded retries. Prefer the existing remote-write route for Prometheus and OTLP for traces. Confirm the selected build's log ingestion and field mapping in rendered fixtures before connecting live.

## 6. Runtime and transfer

```mermaid
sequenceDiagram
    participant A as Alloy
    participant G as Grafana Cloud
    participant O as OpenObserve
    participant P as Pager
    A->>G: Existing delivery continues
    A->>O: Approved scope only
    alt Candidate healthy and parity verified
      O->>P: Staging test notification
    else Candidate unavailable
      A-->>G: Continue incumbent delivery
    end
    Note over O,P: Production paging changes only after authorized transfer
```

## 7. Deployment

Place the candidate in the monitoring boundary with verified isolation. Limit egress/ingress to approved producers and operator paths. Drill restart and restore of the candidate's new data and metadata. No changes to app rollout triggers or Terraform state identity.

## 8. Crosscutting policies

Use redacted allowlisted fields, scoped references and resource bounds. Keep raw administration operator-only until the edition and access configuration support the required roles. Later Olympus reads through its scoped projection. [OpenObserve access model](https://openobserve.ai/docs/user-guide/account-administration/identity-and-access-management/role-based-access-control/)

## 9. Decision record

[ADR 0001](adr/0001-adopt-openobserve-in-phase-zero.md) records the owner's backend and history decision. T1 and T2 still qualify storage and capacity.

## 10. Verification

Run the [test plan](test-plan.md) with local fixtures before live access. Compare approved critical signals and alerts for the same fresh time windows.

## 11. Risks and open decisions

Node capacity and storage pressure, lost or duplicate paging, an in-cluster-only heartbeat, missing PostgreSQL coverage, and scoped access. Resolve measurements in T1, restore in T2, output continuity in T3 and actual alerts and isolation in T4.

## 12. Terms

Fan-out sends one signal stream to two destinations during a bounded comparison. Cutover changes the authoritative destination for fresh telemetry and alerts. Rollback restores collection and notification routing for new events.
