---
status: Draft
feature_size: L
target_surfaces: [backend-service, worker, web-frontend]
---

# Architecture — Operations and usage

## 1. Introduction and goals

Render scoped observation coverage, operational evidence and reconciled usage. [Target architecture](../../ad.md) owns shared deployment and credential boundaries.

## 2. Constraints

Ingest attributable observations and agent usage. Preserve bounded scope and immutable history. The incident service owns incident semantics. Delivery evidence retains release readiness authority.

## 3. Context and scope

```mermaid
C4Context
  Person(viewer, "Owner or observer")
  System(ops, "Olympus operations and usage")
  System_Ext(telemetry, "Authorized telemetry sources")
  System_Ext(execution, "Durable execution")
  System_Ext(incident, "Incident triage")
  Rel(viewer, ops, "Inspects scoped views")
  Rel(telemetry, ops, "Supplies redacted evidence")
  Rel(execution, ops, "Supplies attributable usage")
  Rel(ops, incident, "Looks up scoped incident references")
```

## 4. Solution strategy

An append-only evidence and usage ledger drives replayable read projections. Cross-source keys prevent a source from impersonating another source. Roster matching compares allowed scope, service, time and version separately.

## 5. Building block view

```mermaid
C4Container
  Person(viewer, "Owner or observer")
  System_Boundary(ops, "Operations and usage") {
    Container(ui, "Operations and cost views", "Web frontend")
    Container(api, "Scoped query and intake API", "Backend service")
    Container(worker, "Coverage and usage projector", "Worker")
    ContainerDb(store, "Evidence, cursors and usage records", "Durable storage")
  }
  Rel(viewer, ui, "Reviews coverage and costs")
  Rel(ui, api, "Queries scoped projections")
  Rel(api, store, "Appends validated events and reads materialized views")
  Rel(worker, store, "Rebuilds coverage and aggregates")
```

## 6. Runtime view

```mermaid
sequenceDiagram
  participant Collector
  participant Intake
  participant Ledger
  participant Projection
  participant Viewer
  Collector->>Intake: Observe with authenticated source and event identity
  alt AC-03 scope denied or invalid
    Intake-->>Collector: Deny with redacted reason
  else AC-01 attributable
    Intake->>Ledger: Append once, retain scope and event time
    Projection->>Ledger: Advance cursor and compare roster
    Projection-->>Viewer: Fresh health or AC-02 stale and unknown
  end
```

See [all runtime branches](sequences.md).

## 7. Deployment view

Replay fixtures locally first. Deploy the ingestion endpoint through a scoped cluster service with authenticated source ingress. Isolate credentials, allowlisted product telemetry and protected artifact references. Research storage and retention from measured pilot data before sizing production.

## 8. Crosscutting concepts

Source attributes are claims until verified against source identity and scope. Projection health cannot authorize a production change. Raw telemetry processing and diagnostic agent access each apply redaction before evidence is persisted or attached.

## 9. Architecture decisions

| Decision | Status | Record |
|---|---|---|
| Separate coverage and cost projections from release authorization | Proposed | [Ops projection authority](adr/0001-project-operations-and-usage-as-read-models.md) |

## 10. Quality requirements

Verify replay and unknown-state handling against fixture event order. Compare scope denial through direct queries as well as browser navigation. Check that estimates retain the pricing revision and that a duplicate accepted attempt does not change totals. [Verification plan](test-plan.md)

## 11. Risks and open questions

See [spec §8](spec.md#8-open-questions). Stale source clocks, ambiguous candidate association and incomplete provider usage can distort summaries. Represent them explicitly and withhold verified claims when corroboration fails.

## 12. Glossary

The [product glossary](../../../CONTEXT.md) supplies scope and identity terms. A coverage roster is the versioned expected source set. A usage report is an attributable record for one logical agent attempt. A pricing revision is the immutable input used to estimate cost.
