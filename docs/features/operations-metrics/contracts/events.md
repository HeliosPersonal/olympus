# Event contracts — Operations and usage

| Event | Producer → consumer | Stable envelope |
|---|---|---|
| `ops.observation.recorded.v1` | Authenticated ingest → scoped projector | Event ID, source identity, project/environment, subject/service key, observation and receipt times, state, redacted evidence pointer, optional candidate and roster revision |
| `ops.usage.reported.v1` | Runtime receipt port → usage ledger | Report ID, source provider, project/run/attempt, resolved task/role/model, billing unit and revision, optional superseded report ID, observed time and duration, nullable token counts and cost/currency, cost source and immutable pricing reference for estimates |
| `ops.incident.reference.resolved.v1` | Scoped incident projection → environment projection | Event ID, authenticated upstream append offset, project/environment, observation identity, corroboration status, incident reference and optional authorized task reference |

Encode versions in event types. Accept repeated delivery once and reject conflicting identities. Source verification happens before redaction and persistence. Observation and usage logs each supply independent committed monotonic offsets. The incident feed supplies its own authenticated upstream offset. The evidence link table is a read model. Each projector commits the view mutation and its own stored offset in one transaction. Replays use that cursor and preserve source observation time.

A runtime adapter normalizes cumulative usage to a single full report per provider billing unit and revision. Partial deltas stay with the adapter until it can normalize them. An authoritative billed correction supersedes the earlier estimate for that billing unit by explicitly referencing its report ID. The ledger retains both records, takes only the latest accepted revision of that unit for totals and rejects replacements from another attempt, provider or billing unit. A billed report can only be superseded by another billed report. No event authorizes a deploy.
