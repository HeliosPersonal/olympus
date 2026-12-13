# Data model — Operations and usage

| Entity | Identity and ownership | Required rules |
|---|---|---|
| Coverage roster | `projectId, environmentId, rosterRevision` | Each entry describes verified source identity, service, freshness and expected cadence. The revision is immutable after publication. |
| Operational observation | `projectId, environmentId, sourceId, sourceEventId` | Source and scope claims match authorization. Store observation/receipt timestamps, state, evidence reference and optional candidate reference. An identical replay returns its existing receipt. A different payload at the same identity is a conflict. |
| Evidence link projection | `projectId, environmentId, observationId, relationType, targetId` | Join through scoped references. Treat references from outside the current access boundary as unavailable. Confirmed facts, hypotheses and missing evidence use separate fields. |
| Usage event | `projectId, runId, attemptId, provider, usageReportId` | The run/attempt authority supplies task and role. Record token counts as nullable, duration, integer amount in currency micros, ISO currency when priced, and `billed`, `estimated` or `unavailable`. Estimates require immutable pricing inputs. A later normalized revision of the same billing unit may supersede its prior estimate while retaining history. |
| Projection cursor | `projectId, projectionType` | Atomically update view and cursor against the committed, increasing ledger offset for that projection's source table. Preserve event time separately. Prevent stale workers from moving a newer cursor backward. |

Add unique keys for ingestion and usage identities and indexes by scope/time and run/attempt. Keep raw stack traces and credentials out of ledger storage. Before selecting final retention and migration form, qualify volume and backup behavior under the pilot topology. Initial migration adds the scoped tables without altering the release, run or incident records. Reverse by backing up then dropping the new projections and ledgers only after verification and owner authorization.
