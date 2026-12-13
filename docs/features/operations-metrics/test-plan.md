# Test plan — Operations and usage

| AC | Verification | Observable pass condition | Task |
|---|---|---|---|
| AC-01 | Contract and integration: authorized sources and explicit roster | Every fixture source produces one correctly scoped observation, with roster revision and timestamps available by environment. | T1, T2, T6 |
| AC-02 | Integration: expiry, delayed/missing data, clock skew and overtake | Unknown or obsolete evidence cannot advance canonical health. The UI shows the status and evidence age independently. | T3, T6 |
| AC-03 | Negative API and browser: foreign scope, invalid or revoked source, retired roster revision, redaction and observer direct access | No mutation or disclosure beyond policy. The identity gate denies a revoked source even if old roster data remains. Synthetic credential markers do not survive into storage, intake logs, evidence or prompts. | T2, T6 |
| AC-04 | Replay: equivalent events, wrong digest, cross-scope link and cause unconfirmed | One scoped incident reference and authorized task when applicable. Outdated or unmatched evidence cannot confirm a diagnosis. | T4, T6 |
| AC-05 | Ledger: billed zero, missing price, price revision change, billed correction, cross-unit and missing-parent replacements, replay and distinct retry | Reports apply once. Invalid replacements and billed-to-estimated/unknown downgrades fail without changing totals. Changing the catalog preserves historical estimate inputs. Unknown and zero remain distinguishable. | T1, T5 |
| AC-06 | Browser plus API: mixed currencies, bounded time range, first page without a cursor, stale or incompatible continuation and role/attempt totals | Project and task reports reconcile against fixtures without implicit currency conversion. A stale continuation returns an explicit validation error. Issue description and timestamps remain readable on mobile and with reduced motion. | T5, T6 |

Use recorded or synthetic fixtures in the default suite. Run `npm run build`, `npm test` and the feature Playwright suite on application changes. Test storage migrations against isolated local databases. A separate rollout exercise verifies healthy collectors on an authorized target, usable monitoring across sources, denied foreign scope, verified incident links and reconciliation to reported provider usage. Missing credentials or telemetry keep the live check blocked.
