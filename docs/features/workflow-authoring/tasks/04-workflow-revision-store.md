---
id: "T4"
title: "Persist and publish immutable workflow revisions"
layer: "migration"
deps: ["T3"]
acs: ["AC-05"]
files_hint: ["workflow-authoring/workflow-revision-store.js", "test/workflow-authoring-workflow-revision-store.test.js", "docs/features/workflow-authoring/migrations/01_create_workflow_authoring.up.sql", "docs/features/workflow-authoring/migrations/01_create_workflow_authoring.down.sql"]
status: "todo"
---
# T4 — Persist and publish immutable workflow revisions

## Outcome and boundaries
Implement the feature seam through the listed files and existing scoped extension points. This is a draft handoff. Confirm repository scope, runtime fixture and prerequisites before any execution. Use synthetic provider and data paths only at this stage.

## Acceptance
W03 AC-05. Prove CAS, idempotent response, active version uniqueness, run pinning and rollback of fixture persistence. [Specification](../spec.md#5-acceptance-criteria) · [Runtime](../sequences.md) · [Data model](../data-model.md) · [API](../contracts/openapi.yaml).

## Staged migration inputs
On authorized implementation, promote the [up](../migrations/01_create_workflow_authoring.up.sql) and [down](../migrations/01_create_workflow_authoring.down.sql) SQL unchanged into the owning repository migration sequence. Use an isolated SQLite database with foreign keys enabled. Run the pair on both a fresh database and a representative legacy fixture. Validate down and up again, reject foreign-scope references and duplicate reservation keys, and check original legacy schema and rows after every transition. Application compare-and-swap and provider policy remain separate implementation assertions.

## Verification
First observe the specific acceptance assertion fail in the synthetic fixture. Record the failing line and correct behavior. Then run the standard build and relevant suite from the verified checkout, including node --test test/workflow-authoring-workflow-revision-store.test.js. Record output and explain gated or skipped checks.

## Definition of done
Apply, roll back and reapply the staged pair on isolated SQLite fixtures and preserve legacy rows. Reject foreign-scope references and duplicate reservation keys. Build passes and workflow-revision-store acceptance fixture passes with the specified proof. Capture actual output and skips.
