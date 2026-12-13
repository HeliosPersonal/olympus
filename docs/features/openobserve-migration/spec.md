---
status: Draft
feature_size: L
---

# Specification — OpenObserve migration on Helios

## Context and scope

OpenObserve is the selected telemetry destination for the Phase 0 migration. Helios is a single-node K3s cluster. Alloy currently ships Prometheus metrics, OTLP traces and structured or selected pod logs to Grafana Cloud. Capture active live dependencies under T1. Begin new ingestion at the explicitly recorded start of the overlap for each scope. Historical Grafana logs require no export, backfill, archive, or readable-history handoff. Preserve critical dashboard and alert behavior, plus the small configuration baseline needed to roll back.

## User stories

| ID | Outcome |
|---|---|
| US-01 | As platform owner I know what signals and alerts must continue and what the node can support. |
| US-02 | As operator I can diagnose a staging problem from workload metrics, structured exceptions and correlated traces. |
| US-03 | As release owner I can verify production health and restore the old route if the replacement fails. |

## Acceptance criteria

| ID | Story | Acceptance |
|---|---|---|
| AC-01 | US-01 | Every critical signal and alert has an owner, baseline and expected next sample. Workload and retention measurements support an explicit go/no-go budget for node resources and ingest. |
| AC-02 | US-01 | A pinned, isolated deployment can be rendered, restored from new fixture data and removed in a test. It has a private ingestion route, bounded resources and an explicit storage policy. No changes appear outside the approved infrastructure scope. |
| AC-03 | US-02 | Alloy's fixture preserves signal scope and trace correlation. Candidate outage cannot stop Grafana exports, exhaust local resources, or expose redacted fields. Missing evidence stays unknown. |
| AC-04 | US-02 | In approved staging, required panels and alert rules match baseline thresholds, sustained periods, labels, no-data and recovery. The OpenObserve destination does not page production. Authorized read projections reject other project scopes. |
| AC-05 | US-03 | Approved rollout transfers the pager exactly once per scope. The rollback drill restores current ingestion and notifications. An external heartbeat still detects loss of Helios. A stale or missing candidate observation cannot qualify a release. |
| AC-06 | US-03 | After the measured stability and rollback window, the approved legacy export and notification paths and their scoped credentials can be retired. Record the new owners and evidence. Historical Grafana log migration and deletion are outside this work. |

## Constraints and decisions

- Reuse Alloy and project instrumentation. Start with a pinned OpenObserve single-node topology if the measured limits permit it. Do not select storage backing, retention, or CPU/RAM quotas by guesswork.
- Inventory missing coverage, including PostgreSQL, separately. A gap in the current inventory is not proof of parity and remains visible until covered or explicitly accepted for the pilot.
- Keep operator access private. Practically test authorization for each project and environment before exposing any endpoint or Olympus projection.
- No dependency on future Olympus W05 implementation. Phase 0 delivers provider queries, scoped mapping and acceptance fixtures as input to later product work.

[Design](sad.md) · [Verification](test-plan.md) · [Tracker](tasks/tracker.md)
