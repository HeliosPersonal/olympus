---
id: "T5"
title: "Reconcile Infisical provisioning and narrow secret operations"
layer: "app"
deps: ["T4"]
acs: ["AC-05", "AC-07"]
files_hint: ["environment-integrations/secret-operation-journal.js", "test/environment-integrations-secret-operation-journal.test.js"]
status: "todo"
---
# T5 — Reconcile Infisical provisioning and narrow secret operations

## Outcome and boundaries
Implement the feature seam through the listed files and existing scoped extension points. This is a draft handoff. Confirm repository scope, runtime fixture and prerequisites before any execution. Use synthetic provider and data paths only at this stage.

## Acceptance
W04 AC-05; AC-07. Exercise fixture CRUD and separate starter environment/reference creation with loss after creation, missing grant, version checks, conflicting reference, exact reconciliation and zero value leakage. Test changed-handle replay and mismatched recipient/attempt. [Specification](../spec.md#5-acceptance-criteria) · [Runtime](../sequences.md) · [Data model](../data-model.md) · [API](../contracts/openapi.yaml).

## Verification
First observe the specific acceptance assertion fail in the synthetic fixture. Record the failing line and correct behavior. Then run the standard build and relevant suite from the verified checkout, including node --test test/environment-integrations-secret-operation-journal.test.js. Record output and explain gated or skipped checks.

## Definition of done
Build passes and secret-operation-journal acceptance fixture passes with the specified proof. Capture actual output and skips.
