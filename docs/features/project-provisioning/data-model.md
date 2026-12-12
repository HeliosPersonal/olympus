---
status: "Draft"
owner: "Olympus"
reviewers: []
updated_at: "2026-12-12"
feature_size: "L"
---

# Data model — Provision a starter project

## ER diagram

```mermaid
erDiagram
  PROVISION_PLANS ||--o{ PROVISION_STEPS : owns
  PROVISION_PLANS ||--o{ STAGE_HANDOFF : links
```

## Entities

### `provision_plans`

ProvisionPlan. Mutable execution state with immutable compiled proposal.

| Field | Type | Constraints and use |
|---|---|---|
| `workspaceId` | string | Non-null; owning workspace from session |
| `planId` | string | Non-null opaque identifier |
| `projectSlug` | string | Canonical organization repository slug |
| `templateVersion` | string | Immutable version and digest reference |
| `compiledPlan` | json | Provider hosts, exact private repo, selected environments, secret references and template files digest |
| `fingerprint` | string | Canonical plan digest |
| `expectedRevision` | integer | Workspace version used for authorization |
| `state` | enum | preview, queued, running, retryable, blocked, completed, expired |
| `expiresAt` | UTC timestamp | Only unconfirmed plans expire |

### `provision_steps`

ProvisionStep. Internal record of one externally meaningful action.

| Field | Type | Constraints and use |
|---|---|---|
| `workspaceId` | string | Non-null workspace ID |
| `planId` | string | References confirmed ProvisionPlan |
| `stepKey` | enum | reserve, repository, helios-proposal, register |
| `state` | enum | pending, running, reconcile, complete, retryable, blocked |
| `providerLocator` | string? | Opaque external locator, never a secret |
| `failureKind` | string? | Sanitized operator action code |
| `leaseUntil` | UTC timestamp? | Worker lease expiry |

### `provisioning_stage_handoffs`

StageHandoff. Optional handoff to existing staging execution.

| Field | Type | Constraints and use |
|---|---|---|
| `workspaceId` | string | Owning workspace |
| `planId` | string | Approved provisioning plan |
| `candidateDigest` | string | Verified image digest |
| `taskId`, `runId` | strings | Idempotent system-owned starter identities, scoped to this workspace and project |
| `targetRevision` | non-empty string | Opaque pinned configuration revision, compared exactly |
| `smokeProfileId`, `smokeProfileRevision` | strings | Approved immutable profile binding for this project |
| `deliveryRequestId` | string? | Stable CI request locator |
| `stagingEvidenceId` | string? | Canonical ready StagingEvidence for that exact run, digest, generation and profile |
| `state` | enum | waiting, requested, verified or blocked |

## Indexes

- ProvisionPlan primary key (workspaceId, planId); unique active project slug claim within the workspace enforced atomically at confirmation.
- ProvisionStep (workspaceId, planId, stepKey) is unique; index state and leaseUntil for restart reconciliation. Durable outcome on completed step is immutable.
- StageHandoff (workspaceId, planId, candidateDigest) is unique; the starter Task/Run and handoff are reserved together and reused on concurrent retries. Stage verification references only the matching canonical ready evidence.

## Test fixtures

Create mounted temporary stores with an existing workspace. Verify new tables migrate additively, without changing fixture project IDs or overwriting workspace revisions. Run overlapping confirmation or retry transactions and preserve the original commitment exactly once. Down migration should follow the repository's migration convention after proving backup, or disable the feature and preserve the additive records.

The initialized store lives behind the server. Legacy workspace JSON reads can expose summary metadata via the existing mapper. Unrelated legacy writes must not replace server-authoritative records. Authorize and reconcile inside the same transaction when a transition updates both stores.

## Staged migration

[Apply](migrations/01_create_provisioning_records.up.sql) · [Revert](migrations/01_create_provisioning_records.down.sql). These additive tables preserve the pre-existing workspace and signal tables.
