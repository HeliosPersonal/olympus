---
status: "Draft"
owner: "Olympus delivery lead"
reviewers: ["Independent reviewer"]
updated_at: "2026-12-12"
feature_size: "L"
target_surfaces: ["backend-service", "web-frontend", "worker"]
---

# Software Architecture Document — staging-evidence

## 1. Introduction and goals

Turn a first-class Olympus task into a coherent staging record suitable for owner review and later exact-artifact promotion.

## 2. Constraints

Deploy through the existing GitHub Actions integration using desired state in Helios. Olympus consumes authenticated release evidence and uses project/target bindings. No direct writes from CLI agents.

## 3. Context and scope

The deployment worker records intent and a workflow-run reference. An evidence verification service compares CI and observed target digest. Staging smoke and observation append to the run. The task card presents the verified result and audit trail.

## 4. Solution strategy

Consume a four-stage evidence flow: correlated CI completion, digest-qualified rollout, staging-specific functional smoke, then bounded observation. A policy evaluator has pending, ready, blocked and inconclusive terminal outputs. A ready decision becomes an immutable StagingEvidence record referenced by production approval.

## 5. Building block view

A delivery adapter initiates or observes authorized GitHub Actions. A reconciler reads external outcomes by operation key. A smoke collector records scenario assertions. An observation collector uses a redacted telemetry adapter. A verdict reducer updates evidence and task projection atomically.

## 6. Runtime view

Pin candidate and target revision. Record dispatch key and requested desiredCommit. Compare DeliveryEvidence to projectId, environment, desiredCommit, workflowRunId and imageDigest. A wrong digest blocks. Run synthetic smoke for that same deployment, then pin observation start/end and samples. On missing/negative evidence keep the task blocked and append a structured finding.

## 7. Deployment view

Run Olympus verification in its scoped worker. Deploy application to dedicated Constant Learning staging via Helios pipeline. Use dedicated non-production test identities and a scoped observation client. CI fixture adapter supports local without external services.

## 8. Crosscutting concepts

Deduplicate webhook/delivery events but confirm against trusted GitHub and observed rollout evidence. Verification is rerunnable under new StagingEvidence IDs and never rewrites older evidence. Findings carry run, step, severity, state, evidence and attempt refs.

## 9. Architecture decisions

See ADR 0001 for digest-based evidence and bounded observation. The production gate consumes a stagingEvidenceId; production permissions remain outside this feature.

## 10. Quality requirements

Explicitly test healthy, wrong digest, missing smoke, telemetry timeout and superseded revision. Tenant boundary and inputs are checked before reading evidence. Never infer pass from missing telemetry.

## 11. Risks and technical debt

Observation semantics depend on available telemetry signals. If trusted signal coverage cannot be validated, mark inconclusive. Keep pilot evidence redaction verifiable on fixture data and reserve retention policy tuning for actual measured usage.

## 12. Glossary

ReleaseTarget pins intended workload. DeliveryEvidence is the read-only verified CI/deployment correlation. StagingEvidence pins a verdict and its immutable sources for the production reviewer.

Working inputs: [Data model](data-model.md) · [Versioned contract](contracts/interface.md) · [OpenAPI](contracts/openapi.yaml) · [Sequences](sequences.md) · [UI flows](ux-flows.md) · [Screens](screens.md)
