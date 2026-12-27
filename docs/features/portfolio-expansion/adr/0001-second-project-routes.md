---
status: Accepted
owner: "Olympus owner"
reviewers: []
updated_at: "2026-12-27"
feature_size: "unclassified"
ticket: "T15"
---

# 0001 — Provision a small second project with distinct staging and production

- **Status:** Accepted
- **Date:** 2026-12-27
- **Deciders:** Olympus owner, readiness interview

## Context

The product exit check needs one existing project and one newly provisioned project. Constant Learning supplies the production-only route.

## Decision drivers

- Prove provisioning, independent policies and approvals without granting access to the first project.

## Considered options

1. A new small project exercises provisioning and both environments.
2. Overflow has two environments and requires reconciliation of its current production workflow. A synthetic staging fixture proves the staging case alone.

## Decision outcome

Use a newly provisioned small project with separate staging and production for the second end-to-end route. Fix the exact repository and resource names in the provisioning plan.

## Consequences

**Positive**

- One new project covers provisioning, isolation and both environments.

**Negative**

- A separate onboarding and owner approval will be required.

**Neutral**

- Constant Learning remains the first project.

## Links

- [Spec](../spec.md) (AC-05, AC-06, AC-10, AC-15)
- [SAD](../sad.md#runtime-boundaries)
- [T15](../tasks/t15.md)
- [Readiness interview](../../../idea-brief.md)
