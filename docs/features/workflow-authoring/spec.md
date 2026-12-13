---
status: Draft
ticket: W03
---
# Specification — Workflow authoring and agent policies

## 1. Context
Trace PR-03, PR-05, PR-06, PR-10, PR-13 and PA-03, PA-04, PA-08 through the [PRD](../../prd.md) and [product acceptance](../../product-acceptance.md). [Durable execution](../durable-execution/sad.md) owns run snapshots. [Production promotion](../production-promotion/sad.md) owns the production decision and claim. W04 owns verified target and protection policy. W01 supplies identity and roles.

## 2. Constraints
Use verified project scope and versioned data. Readers receive scoped redacted projections. Missing dependencies block the affected command. Decisions that confer external authority remain governed by their upstream owners.

## 3. Goals and exclusions
Edit a typed workflow visually or with a keyboard. Publish immutable executable and display revisions. Pin ordered target selection and effective model and spending policies without changing historic work. Arbitrary commands, literal cyclic workflows, new model providers and production authorization are outside editor authority.

## 4. User stories
- **US-01.** As an owner I can edit a typed workflow visually or with a keyboard and see actionable validation.
- **US-02.** As an owner I can select and order eligible environments and inspect release gates.
- **US-03.** As an owner I can assign role models and budgets, publish an immutable revision and inspect history. As an observer I only see permitted redacted records.

## 5. Acceptance criteria
| ID | Story and category | Given, when and then |
|---|---|---|
| AC-01 | US-01 · happy | Given an editable draft, inserting a UI testing block into either of two branches by pointer or keyboard yields the same typed dependency and join behavior. Moving coordinates alone leaves dependencies unchanged. |
| AC-02 | US-01 · error | Given an invalid graph, validate and publish return deterministic issues for cycles, missing or incompatible sockets, unsatisfied joins and unreachable required stages. Active revision stays unchanged. |
| AC-03 | US-02 · invariant | Given staging-only, staging followed by production, production-only and custom targets, publication pins the selected order. A production path requires an applicable artifact verification policy and manual owner gate on every route, including alternate branches. A bypass blocks publication. A production-only draft, rehearsal and publication remain possible with an explicit release-blocked diagnostic when substitute proof policy is missing. Actual dispatch requires current exact proof and decision. |
| AC-04 | US-03 · cross-context | Given detected runtimes and role scopes, publishing pins model ID, budget and approved replacements. If the chosen model disappears, dispatch blocks or uses only a preapproved equivalent within budget. A model edit never enlarges permissions. |
| AC-05 | US-03 · concurrency | Given an in-flight run and two concurrent requests by the same owner publishing against one draft, just one revision activates, a replay returns it, and the old run keeps graph, target order, layout and policy snapshots. |
| AC-06 | US-03 · authorization | Given an observer, expired session or unrelated project, save, validate or publish cannot change state or disclose an inaccessible draft or historic revision. |

## 6. Non-functional requirements
For identical graph and policy inputs, sorted issue codes and paths are byte-identical across repeated runs. Publication and audit commit together. Pointer and keyboard workflows operate at 390 px and desktop widths with reduced motion.

## 7. Measures
Count publication results, blocked reasons, role model substitutions and runs referencing older revisions. Attribute model cost as measured, estimated or unknown.

## 8. Open questions
- **Execution lead.** Verify graph limits and equivalent-model calibration before enabling product defaults. Use explicit bounded fixture catalogues in the meantime.
- **Release owner and W04 maintainer.** Supply a verified substitute policy before live production-only dispatch. Publication can retain a release-blocked diagnostic.
- **Identity and task workspace leads.** Verify role and project membership changes and run lookup compatibility before connecting editor writes to production UI.
