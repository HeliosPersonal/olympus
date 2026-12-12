---
status: "Draft"
owner: "Olympus"
reviewers: []
updated_at: "2026-12-12"
feature_size: "M"
---

# Data model — Existing repository onboarding

## ER diagram

```mermaid
erDiagram
  ONBOARDING_PREVIEWS }o..o| REPOSITORY_REGISTRATIONS : confirms
```

## Entities

### `onboarding_previews`

OnboardingPreview. One proposed import or rescan review per preview identifier.

| Field | Type | Constraints and use |
|---|---|---|
| `workspaceId` | string | Non-null; owning workspace from session |
| `previewId` | string | Non-null opaque identifier, scoped to workspace |
| `repositoryId` | string | Canonical provider repository ID |
| `baseRef` | string | Canonical refs/heads/ branch chosen at preview; omitted input resolves to the current provider default branch |
| `discoverySha` | string | Immutable resolved source revision |
| `inventory` | json | Normalized, tracked relative file references and candidate bindings |
| `expectedRevision` | integer | Workspace version against which the review was built |
| `expiresAt` | UTC timestamp | Expiry after which owner requests a fresh preview |
| `state` | enum | review, confirmed or expired |
| `projectId` | string? | Set to authoritative project ID after confirmation |

### `repository_registrations`

RepositoryRegistration. Stable mapping from authorized provider identity to existing project.

| Field | Type | Constraints and use |
|---|---|---|
| `workspaceId` | string | Non-null workspace ID |
| `repositoryId` | string | Non-null canonical provider ID |
| `projectId` | string | Non-null authoritative project ID |
| `baseRef` | string | Confirmed refs/heads/ branch; changes require a fresh authorized preview |
| `discoverySha` | string | Last confirmed discovery revision, never an execution pin |
| `bindings` | json | Ordered environment bindings and nullable Infisical references |

## Indexes

- OnboardingPreview (workspaceId, previewId) identifies one immutable review; index expiresAt for expiry cleanup.
- RepositoryRegistration (workspaceId, repositoryId) enforces one project per repository; (workspaceId, projectId) prevents silently adopting multiple repos into one project.

## Test fixtures

Create mounted temporary stores with an existing workspace. Verify new tables migrate additively, without changing fixture project IDs or overwriting workspace revisions. Run overlapping confirmation or retry transactions and preserve the original commitment exactly once. Down migration should follow the repository's migration convention after proving backup, or disable the feature and preserve the additive records.

The initialized store lives behind the server. Legacy workspace JSON reads can expose summary metadata via the existing mapper. Unrelated legacy writes must not replace server-authoritative records. Authorize and reconcile inside the same transaction when a transition updates both stores.

## Staged migration

[Apply](migrations/01_create_onboarding_records.up.sql) · [Revert](migrations/01_create_onboarding_records.down.sql). These additive tables preserve the pre-existing workspace and signal tables.
