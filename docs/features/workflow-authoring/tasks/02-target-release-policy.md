---
id: "T2"
title: "Validate real target order and release paths"
layer: "domain"
deps: ["T1"]
acs: ["AC-03"]
files_hint: ["workflow-authoring/target-release-policy.js", "test/workflow-authoring-target-release-policy.test.js"]
status: "todo"
---
# T2 — Validate real target order and release paths

## Outcome and boundaries
Implement the feature seam through the listed files and existing scoped extension points. This is a draft handoff. Confirm repository scope, runtime fixture and prerequisites before any execution. Use synthetic provider and data paths only at this stage.

## Acceptance
W03 AC-03. Test staged, custom and production-only chains, deployment node bindings and bypass branches. Allow visible release-blocked publication without equivalent policy. Verify zero production dispatch until exact proof and approval. [Specification](../spec.md#5-acceptance-criteria) · [Runtime](../sequences.md) · [Data model](../data-model.md) · [API](../contracts/openapi.yaml).

## Verification
First observe the specific acceptance assertion fail in the synthetic fixture. Record the failing line and correct behavior. Then run the standard build and relevant suite from the verified checkout, including node --test test/workflow-authoring-target-release-policy.test.js. Record output and explain gated or skipped checks.

## Definition of done
Build passes and target-release-policy acceptance fixture passes with the specified proof. Capture actual output and skips.
