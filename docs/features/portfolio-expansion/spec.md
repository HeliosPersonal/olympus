---
status: Draft
authority: ARCH-01–15
---

# Specification — Portfolio features after the production-only proof

## 1. Context

Extend the verified core to existing and new projects, configurable workflow and release routes, and ongoing operations without changing the owner approval boundary.

## 2. Scope

Execute this package through the [active queue](../../implementation-plan.md). The [owner decisions](../../architecture-decisions.md) define the baseline. Earlier dossiers are reference material.

## 3. Boundaries

Live work needs scoped authorization. Retain secret-free evidence. Keep deployment and rollback approval candidate-specific.

## 4. User stories

### US-01

As the Olympus owner, I want to extend the verified core to existing and new projects, configurable workflow and release routes, and ongoing operations without changing the owner approval boundary so that I can verify the next phase against concrete evidence.

## 5. Acceptance criteria

### AC-01 — Import existing repositories and review immutable target bindings

Preview repository identity, canonical ref, target and cluster bindings, then persist an explicit owner-confirmed revision. Imports are idempotent and can represent production-only projects, existing resources, and unknown or conflicting bindings.

### AC-02 — Add scoped portfolio task and evidence views

Open and triage tasks across projects. Show graph revision, evidence, finding ownership and checkpoint from the Rust API. An observer can browse redacted evidence without mutating tasks, and clients cannot cross project boundaries.

### AC-03 — Publish immutable workflow revisions from the visual builder

The owner edits a draft in Olympus, validates graph edges, joins, role bindings and release dependencies, and publishes an immutable revision in PostgreSQL. Active runs retain their graph. An earlier revision can be reactivated for future runs. Export secret-free, versioned data.

### AC-04 — Edit independent branch, target and verification policies

Expose versioned selections for project triggers, ordered environment chains, QA requirements and observation profiles. Accept staging-only, production-only and staging-plus-production, including development-to-staging and main-to-production. Reject unsupported policy, route cycles and any attempted removal of production approval.

### AC-05 — Exercise isolated staging on a second project or synthetic target

Prove explicitly authorized staging on a route with its own data, identity and telemetry. A development push or staging job cannot affect production. The independent proof path binds candidate and staging observations before any later production approval.

### AC-06 — Plan and reconcile provisioning of a new project

Produce a versioned plan for repository, environment bindings, namespace policy and required integrations. Require the owner to confirm exact intended effects. Reconcile already-completed provider actions after interruption and avoid duplicating repositories or exposing credentials.

### AC-07 — Configure authenticated integrations and project capabilities

Resolve project and environment grants for GitHub, Kubernetes, Infisical, workflow tools and telemetry. Keep owner/observer separate from machine authorization. Scope reference discovery and actions to the intended identity, record access outcomes, and deny cross-project and alternate-origin requests.

### AC-08 — Aggregate redacted telemetry, incident evidence and model usage

Use scoped OpenObserve projections for current health and incidents, separating facts, hypotheses and missing coverage. Track token, duration and cost by run and role, including billed, estimated and unknown evidence without double count.

### AC-09 — Exercise portability checks and the Azure Blob migration path

Validate backup and restore, independent worker scaling and portable workflow export. Rehearse copying private artifact payloads with stable IDs and checksums from Helios storage to Azure-compatible test storage. No live cloud writes or artifact migration under a draft.

### AC-10 — Validate the full-product exit criteria across two independent routes

Run an existing and a newly provisioned project through at least two policy routes. Demonstrate role-separated work, stable workflow revisions, accessible views, verified evidence, contextual incidents, exact manual production approvals and recovery. Preserve intentional holds and record remaining product gaps.

## 6. Verification

Use the [test plan](test-plan.md) and [tracker](tasks/tracker.md).
