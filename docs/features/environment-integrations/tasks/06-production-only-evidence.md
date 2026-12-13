---
id: "T6"
title: "Verify equivalent proof without granting production authority"
layer: "domain"
deps: ["T5"]
acs: ["AC-06"]
files_hint: ["environment-integrations/production-only-evidence.js", "test/environment-integrations-production-only-evidence.test.js"]
status: "todo"
---
# T6 — Verify equivalent proof without granting production authority

## Outcome and boundaries
Implement the feature seam through the listed files and existing scoped extension points. This is a draft handoff. Confirm repository scope, runtime fixture and prerequisites before any execution. Use synthetic provider and data paths only at this stage.

## Acceptance
W04 AC-06. Reject no policy, cross-workspace/project/target receipt, stale or superseded evidence ID/revision, different digest and bypass claims. Verify typed handoff into promotion and regression of the pilot path that consumes stagingEvidenceId. [Specification](../spec.md#5-acceptance-criteria) · [Runtime](../sequences.md) · [Data model](../data-model.md) · [API](../contracts/openapi.yaml).

## Verification
First observe the specific acceptance assertion fail in the synthetic fixture. Record the failing line and correct behavior. Then run the standard build and relevant suite from the verified checkout, including node --test test/environment-integrations-production-only-evidence.test.js. Record output and explain gated or skipped checks.

## Definition of done
Build passes and production-only-evidence acceptance fixture passes with the specified proof. Capture actual output and skips.
