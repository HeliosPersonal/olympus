---
status: Draft
feature_size: L
---

# Specification — Operations and usage

## 1. Context

The pilot [staging evidence](../staging-evidence/spec.md), [production promotion](../production-promotion/spec.md), [incident triage](../incident-triage/spec.md) and [durable execution](../durable-execution/spec.md) own health, authorization, incidents and runs. This package supplies collection coverage and read projections across projects. It joins those authorities by scoped references. [Product requirements](../../prd.md) PR-07, PR-08 and PR-12 and [acceptance](../../product-acceptance.md) PA-05–07 and PA-09 drive the scope.

## 2. Goals

- See health, missing coverage and evidence age for each bound service and environment.
- Trace a diagnosed exception to its scoped evidence, incident, candidate and optional backlog task.
- Reconcile measured and estimated usage on every run, role, task and project with auditable price inputs.

## 3. Non-goals

Replacing source collectors or the incident workflow, exporting secret values, dynamically changing a production workload, and combining records from projects outside the viewer's grants.

## 4. User stories

### US-01: Understand what is healthy and what cannot be observed

An owner or observer views application, workload/node, gateway and data store indicators for a permitted environment.

### US-02: Follow a diagnosis and its evidence

An owner or observer opens a redacted and version-correlated operational record without crossing project boundaries.

### US-03: Measure the cost of agent work

An owner or observer views per-attempt and aggregate usage with source and pricing context.

## 5. Acceptance criteria

### AC-01 (US-01) — happy path

A verified roster with samples from all assigned sources produces scoped coverage and health rows with observation time, expected next sample, provenance and current candidate if known.

### AC-02 (US-01) — error

Missing, expired, regressing and inconclusive evidence produces distinguishable states. Gaps never turn into healthy status or release readiness.

### AC-03 (US-02) — authorization

Forged collector data, cross-project evidence and viewer requests outside their grant cannot alter or reveal another project's records. Records and traces remove test credentials before storage, projection or agent intake.

### AC-04 (US-02) — cross-context

A confirmed signal links to the existing incident service. Replayed evidence links the same incident and confirmed root cause, or displays the known facts and hypotheses and the reason a cause is unconfirmed. Follow-up creation uses the incident owner and policy.

### AC-05 (US-03) — domain invariant

Usage reports keyed by provider attempt and report identity apply once. Measured, estimated and unavailable cost stay distinct, and changing a price catalog never silently changes earlier estimates.

### AC-06 (US-03) — happy path

Using one synthetic task with multiple attempts and roles, the usage view reconciles recorded events to totals by task, model and project, and shows currency, pricing revision, missing usage and execution duration.

## 6. Non-functional requirements

Fixture writes and projections are scoped by project and environment and leave no ambient credentials in saved telemetry. An unbounded time range fails validation. Projection resumes from a durable cursor and reprocessing yields the same totals. User queries have bounded page sizes. The first page may omit its cursor. Continuations require the matching scope, filter and snapshot in their cursor. Keep ingestion and projection services within distinct capabilities.

## 7. Metrics / KPIs

Track source coverage and age by service/environment, unknown-sample percentage, evidence redaction/denial counts, unmatched release links, ingestion lag, allocation variance and percentage of estimated or unpriced usage. The pilot measures these before the owner sets sustained operating thresholds.

## 8. Open questions

| Question | Owner | Due |
|---|---|---|
| Approved coverage roster, source identities and per-source freshness thresholds | Platform owner | Before any real collector is authorized |
| Privacy retention and investigation export scope | Product and security owners | Before production telemetry ingestion |
| Price catalogue source, currency conversion if adopted and usage invoice variance threshold | Product owner | Before portfolio spend enters product release acceptance |
