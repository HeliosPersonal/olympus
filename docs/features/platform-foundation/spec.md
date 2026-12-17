---
status: Draft
authority: ARCH-01–29
---

# Specification — Platform foundation and OpenObserve

## 1. Context

Complete the reviewed Phase 0 delivery boundary and observability migration without a standing Constant Learning staging environment.

## 2. Scope

Execute this package through the [active queue](../../implementation-plan.md). The [owner decisions](../../architecture-decisions.md) define the baseline. Earlier dossiers are reference material.

## 3. Boundaries

Live work needs scoped authorization. Retain secret-free evidence. Keep deployment and rollback approval candidate-specific.

## 4. User stories

### US-01

As the Olympus owner, I want to complete the reviewed Phase 0 delivery boundary and observability migration without a standing Constant Learning staging environment so that I can verify the next phase against concrete evidence.

## 5. Acceptance criteria

### AC-01 — Reconcile production-only topology against repository evidence

Validate repository identities and baseline revisions, map current Constant Learning target, DNS, approved Infisical references, TLS, legacy deploy triggers and neighboring workloads. Preserve the accepted F01–F04 reports. Record each unverifiable binding as a live hold.

### AC-02 — Render the protected Constant Learning target and denied scopes

Create a fixture descriptor for the current production target and render project-scoped permissions. A fixture identity cannot mutate neighboring apps, or invoke deploy without a fresh approval. Rehearse a dedicated namespace fallback without changing the existing workload.

### AC-03 — Rehearse routing and rollback without a live infrastructure move

Replay the safe target switch and rollback with synthetic state; if the baseline scope cannot be proven, document the dedicated namespace prerequisite. Preserve Terraform backend identity and stop on unexpected replacements.

### AC-04 — Baseline telemetry coverage and single-node capacity

Inventory current Alloy exporters, alert authority, required signal roster and node headroom. Set evidence-based cutoffs and agreed restore and overlap criteria. Exclude old Grafana logs from export, backfill, and retention.

### AC-05 — Render OpenObserve and prove restore of new telemetry

Render pinned private OpenObserve, storage protection and bounded resources; restore only new fixture data and metadata. No changes outside the accepted plan scope.

### AC-06 — Prove isolated Alloy fan-out and alert continuity

Exercise per-signal scoped forwarding, label validation, retry and candidate unavailability without interrupting incumbent export. Redact test secrets; unlabeled or foreign signals are denied candidate delivery.

### AC-07 — Qualify OpenObserve with authorized non-production telemetry

Use approved non-production fixtures and scoped platform signals without creating a Constant Learning staging environment. Compare rule timing, no-data and recovery. Confirm private query scope, test-only notifications and external heartbeat.

### AC-08 — Shift production telemetry and paging after explicit approval

Switch by verified scope under production authorization. Exactly one authoritative production notification route per scope. Validate external heartbeat and execute the rehearsed rollback test or stop.

### AC-09 — Retire old exporters after the verified overlap

After agreed stability and separate retirement approval, remove retired export/notification configuration and revoke scoped credentials. Retain configuration evidence required for rollback within the agreed window. Never copy or archive old logs.

### AC-10 — Reach OpenObserve at its own hostname behind a login

Make the OpenObserve UI reachable at `observe.devoverflow.org` through the existing Cloudflare Tunnel and `ingress-nginx`, only after Cloudflare Access and the OpenObserve login. Keep gRPC ingestion private and make no change outside the accepted plan scope. Added on the owner's request of 2026-12-17.

## 6. Verification

Use the [test plan](test-plan.md) and [tracker](tasks/tracker.md).
