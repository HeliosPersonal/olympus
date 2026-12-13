# Pre-implementation gate

Date: 2026-12-12. This is the current documentation gate. The [historical SDD audit](sdd-readiness-audit.md) preserves earlier findings and the remediation record.

## Status by scope

| Scope | Status | Evidence and consequence |
|---|---|---|
| Portfolio requirements and architecture | Product planning baseline | [PRD](prd.md), [target AD](ad.md), [product acceptance](product-acceptance.md) and [full-product workstreams](product-workstreams.md) establish the product scope, boundaries, cross-feature tests and remaining packages. |
| Initial delivery slice | Seven feature dossiers with machine-readable task plans | Specs, SADs, ADRs, contracts, runtime flows, test plans and 61 existing task cards. Feature artifacts still carry their recorded decision statuses. Their dependencies and AC coverage can be checked locally. |
| Strict SDD full-route signoff | Open | The seven pilot SADs each reference one Accepted ADR. Each of the five new SADs references one Proposed ADR. Installed SDD 2.4.1 design DoD calls for a closed ADR inventory and 5–12 for M or 10–15 for L/XL. Review substantive decisions and any route exception explicitly. The evidence below covers structural and content review without attesting to unobserved interactive stages. |
| Entire product implementation | On hold | W01–W05 have linked draft dossiers, manifests and planning-only routes. The approved decisions, integration fixtures and independent checks listed by each dossier are required before execution. The original 61 cards cover the initial delivery slice. |
| Live staging and production | Separately gated | Helios T8 needs an authorized isolated staging target, verified producer and live evidence. Production T8 needs separately verified denial of legacy or alternate paths and explicit approval of the tested candidate. Fixtures can establish contracts and negative cases. |

## Artifact index and applicability

| Stage | Product or pilot evidence | How to interpret it |
|---|---|---|
| Interview, survey, glossary, roadmap, size | [Idea brief](idea-brief.md), [baseline map](architecture-map.md), [glossary](../CONTEXT.md), [roadmap](roadmap.md), package `.size` and `.route` files | Existing answers and accepted constraints are planning inputs. Seven existing bundles request the Full route. |
| Specify and clarify | [PRD](prd.md), `spec.md` and `clarifications.md` within each pilot package | Scenarios, acceptance criteria and recorded questions. Future packages need their own linked ACs and constraints. |
| Design, ADR and sequences | [Target AD](ad.md), reference SAD and ADRs per package, [flow coverage](feature-flow-coverage.md), and `sequences.md` per package | Design evidence is separate from as-built mappings. Confirm each boundary, role and fallback before claiming a stage complete. |
| UX flows and screens | [Design system](design-system.md), six UI-bearing package surfaces, `ux-flows.md` and `screens.md` | Helios delivery exposes a CI/worker integration rather than its own browser surface. User UI for displaying its evidence is owned by staging evidence. |
| Data model and migration | Six pilot package models and five product draft models, with staged reversible migrations | Helios configuration owns desired state in Git and evidence in the CI/API boundary. Olympus storage is owned by the consuming package. Confirm fresh install, rollback and compatible upgrade before authorizing a migration task. |
| API and events | Eleven application OpenAPI documents, plus Helios workflow dispatch and delivery evidence contracts | Each package owns its interface. Onboarding has an internal transactional audit event. Provenance, negative paths, and replay checks remain part of the task-specific evidence. |
| Tasks and test plan | [Plan](implementation-plan.md), seven manifests and trackers with package test plans, [product acceptance](product-acceptance.md) | Every pilot AC must link to a verification and a defined task. Run repository build and tests for code changes. A planning check records links and expected behavior. |
| Implement, Review, Ship | Task execution packets, future code review records and release evidence | These happen after the documentation gate for the selected scope. The SDD review skill's code gate needs actual implementation. |

## Before dispatch

Phase 0 now includes the [OpenObserve migration](features/openobserve-migration/tasks/tracker.md) after F06. Its six new cards are outside the previous verification totals below. The staged and production changes use distinct authorization gates.

1. Select the next card in the [single-task queue](implementation-plan.md#one-task-at-a-time). Verify the package, exact criteria, route, worktree base and allowed scopes in both client contexts. Confirm the card's task status in the manifest and tracker.
2. Verify the dependencies and all named prerequisites against evidence. For an unresolved product workstream, first finish its pre-implementation dossier and independent review. Don’t promote a whole release on the strength of a single pilot card.
3. Keep F05 and later implementation pending while formal planning decisions are open. [F04](foundation/layout.md) has verified naming and fixture descriptors. The remote rename remains a separate decision.
4. For a live gate, record the approved owner, target, permissible action and observation or rollback evidence. The serial queue pauses at its first mandatory blocker unless an owner-approved order changes. In particular, completing the Helios package includes a live T8, so subsequent packages cannot be called available in that queue before T8 passes.

## Independent review and local verification

| Review pass | Findings acted on | Evidence limit |
|---|---|---|
| Pilot planning critic | Added missing runtime branches and explicit acceptance trace in all seven packages. Aligned SAD C4 views and ADR inventory. Clarified the simulated staging handoff and real promotion T7/T8 split. | The critic rechecked the pilot runtime and architecture dossier structure. Formal SDD signoff stays open. |
| Product and W03/W04 reviewer | Added release acceptance for multi-project isolation, production-only, superseded evidence, graph joins, accessible motion and scoped secrets. Reconciled target-bound gate types, resumable Infisical setup, grant revocation and equivalent-proof handoffs. | The follow-up verified draft contracts and migration fixtures. Protected live transfer, producer receipts, rollback and alternate-path denial still need implementation and live evidence. |
| W01/W02/W05 reviewer | Aligned canonical Start, revision fences and cookie protection with identity. Corrected scoped evidence, replay offsets, usage corrections, billing provenance and API schema behaviors. | The follow-up checked the contracts and actual SQLite rejection paths. Provider authentication, route parity and actual measurements require later verification. |

Local checks recorded 12 feature dossiers, 93 acceptance criteria, 91 cards and 337 OpenAPI schema references. The 61 pilot cards and 30 planning-only cards retain their scope and tracker state. All five new migration pairs applied, reversed and reapplied using isolated SQLite data. Tests checked legacy-row preservation, scope, deduplication and denial of invalid corrections.

`npm run build` completed. `npm test` passed 22 of 22. The isolated browser fixture suite passed 16 of 16 with a separate local database and Google and Infisical credentials disabled. The browser reported React Flow and ResizeObserver warnings. The build reported existing bundler warnings. These runs exercise the current application and planning tooling. They do not execute the 30 planned cards or prove live integrations. Mermaid blocks were checked structurally and were not rendered as part of this verification.
