---
status: "Draft"
owner: "Olympus"
reviewers: []
updated_at: "2026-12-12"
feature_size: "M"
---

# Data model — Evidence-backed incident triage

## ER diagram

```mermaid
erDiagram
  OPERATIONAL_INCIDENTS ||--o{ OPERATIONAL_SIGNAL_RECEIPTS : rolls_up
```

## Entities

### `operational_signal_receipts`

SignalReceipt. Verified intake receipt retains digest and correlation pointer rather than raw provider body.

| Field | Type | Constraints and use |
|---|---|---|
| `workspaceId` | string | Derived from source binding |
| `sourceId` | string | Approved source identity |
| `eventId` | string | Unique within source |
| `payloadDigest` | string | Digest of canonical sanitized event |
| `incidentId` | string | Authoritative correlation target |
| `receivedAt` | UTC timestamp | Server receipt time |

### `operational_incidents`

Incident. One finding per scoped correlation key.

| Field | Type | Constraints and use |
|---|---|---|
| `workspaceId` | string | Non-null workspace |
| `incidentId` | string | Server-issued opaque identity |
| `projectId` | string | Scoped project |
| `environment` | string | Verified target environment |
| `ruleId` | string | Server-bound allowlisted operational rule |
| `normalizedFingerprint` | string | Normalized symptom key |
| `versionKey` | string | Verified digest or explicit unknown sentinel |
| `firstSeen` | UTC timestamp | Minimum observation time |
| `lastSeen` | UTC timestamp | Maximum observation time |
| `sampleCount` | integer | Count of distinct accepted source events |
| `state` | enum | unverified, verified, linked |
| `evidenceRefs` | json | Bounded and redacted authoritative evidence locators |
| `linkedTaskId` | string? | One authoritative backlog task ID |

## Indexes

- SignalReceipt (workspaceId, sourceId, eventId) is unique. Same event ID and different canonical digest is a conflict.
- Incident (workspaceId, projectId, environment, ruleId, normalizedFingerprint, versionKey) is unique including explicit unknown version. Never rewrite an unknown-version row into a known version implicitly.
- Index (workspaceId, projectId, environment, lastSeen); backlog sourceRef unique in the workspace.

## Test fixtures

Create mounted temporary stores with an existing workspace. Verify new tables migrate additively, without changing fixture project IDs or overwriting workspace revisions. Run overlapping confirmation or retry transactions and preserve the original commitment exactly once. Down migration should follow the repository's migration convention after proving backup, or disable the feature and preserve the additive records.

The initialized store lives behind the server. Legacy workspace JSON reads can expose summary metadata via the existing mapper. Unrelated legacy writes must not replace server-authoritative records. Authorize and reconcile inside the same transaction when a transition updates both stores.

## Staged migration

[Apply](migrations/01_create_operational_incidents.up.sql) · [Revert](migrations/01_create_operational_incidents.down.sql). These additive tables preserve the pre-existing workspace and signal tables.
