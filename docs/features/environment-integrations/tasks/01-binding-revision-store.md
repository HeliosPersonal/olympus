---
id: "T1"
title: "Persist stable project environments and bindings"
layer: "migration"
deps: []
acs: ["AC-01"]
files_hint: ["environment-integrations/binding-revision-store.js", "test/environment-integrations-binding-revision-store.test.js", "docs/features/environment-integrations/migrations/01_create_environment_integrations.up.sql", "docs/features/environment-integrations/migrations/01_create_environment_integrations.down.sql"]
status: "todo"
---
# T1 — Persist stable project environments and bindings

## Outcome and boundaries
Implement the feature seam through the listed files and existing scoped extension points. This is a draft handoff. Confirm repository scope, runtime fixture and prerequisites before any execution. Use synthetic provider and data paths only at this stage.

## Acceptance
W04 AC-01. Create standalone and custom bindings without deployment, compare expected versions, preserve migration and rollback fixture. [Specification](../spec.md#5-acceptance-criteria) · [Runtime](../sequences.md) · [Data model](../data-model.md) · [API](../contracts/openapi.yaml).

## Staged migration inputs
On authorized implementation, promote the [up](../migrations/01_create_environment_integrations.up.sql) and [down](../migrations/01_create_environment_integrations.down.sql) SQL unchanged into the owning repository migration sequence. Use an isolated SQLite database with foreign keys enabled. Run the pair on both a fresh database and a representative legacy fixture. Validate down and up again, reject foreign-scope references and duplicate reservation keys, and check original legacy schema and rows after every transition. Application compare-and-swap and provider policy remain separate implementation assertions.

## Verification
First observe the specific acceptance assertion fail in the synthetic fixture. Record the failing line and correct behavior. Then run the standard build and relevant suite from the verified checkout, including node --test test/environment-integrations-binding-revision-store.test.js. Record output and explain gated or skipped checks.

## Definition of done
Apply, roll back and reapply the staged pair on isolated SQLite fixtures and preserve legacy rows. Reject foreign-scope references and duplicate reservation keys. Build passes and binding-revision-store acceptance fixture passes with the specified proof. Capture actual output and skips.
