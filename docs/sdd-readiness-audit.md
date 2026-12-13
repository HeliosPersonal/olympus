# Olympus SDD readiness audit

This is the historical audit and remediation record. Use the [current pre-implementation gate](pre-implementation.md) for the documentation, queue and live status.

**Verdict: hold the full implementation queue.** The 61 cards form a useful planning baseline. Read-only discovery can start. Do not feed the entire plan to the SDD implement engine until the cross-repo dispatch, migration inputs, and release safety contracts below are corrected.

The audit used the local Olympus working tree, its seven planning bundles, the installed SDD 2.4.1 skills, and the tracked delivery configuration of Helios and Constant Learning. Three independent read-only agents reviewed formal SDD coverage, task readiness, and architecture coherence. No live access or deployment was attempted.

## Stage coverage

| Stage | Evidence | Verdict |
|---|---|---|
| Interview | [Idea brief](idea-brief.md), owner decisions and independently reviewed risks | Completed for roadmap purposes. Live unknowns remain documented. |
| Roadmap | [Roadmap](roadmap.md) and [implementation sequence](implementation-plan.md) | Eight ordered increments and seven feature packages identified. |
| Classify Size | Seven `.size` and `.route` files | Recorded. All routes are `full`. That is a planning choice, not evidence that every formal stage passed. |
| Specify and Clarify | Seven Draft specs; dedicated clarification records for onboarding, provisioning and incident triage | Specifications and acceptance criteria exist. Four bundles lack equivalent clarification records. Several verification targets still need measurable thresholds or explicit owners for resolving them. |
| Glossary and UX Flows | No canonical `CONTEXT.md`; five UX flow artifacts | Glossary missing. Production promotion declares a frontend but lacks its own UX flow. Helios delivery has no user-facing UI and needs an explicit N/A rationale. |
| Design, ADR and Sequences | Seven Draft SADs with Accepted planning ADRs. Four separate sequence artifacts; three bundles have flows embedded in SADs. | Design baselines exist. Four bundles lack the full C4 context/container pair. Sequence coverage is not traceable per story or acceptance criterion across all bundles. |
| Data Model and API | Six data models, six OpenAPI files and a CI evidence contract for Helios delivery | The three task cards classified as migrations lack the staged reversible SQL pairs. Async events and API reconciliation reports are incomplete. Producer/consumer agreement has a material gap below. |
| Screens, Tasks and Plan Tests | Screen artifacts for the six UI-bearing bundles. 61 cards, seven manifests and seven test plans. | Structure, local links, dependencies and AC coverage pass. Task prerequisites, test discovery and cross-feature contracts do not all pass. |
| Implement, Review and Ship | No new planned feature implementation or release evidence | Not started. This planning audit is not the post-implementation SDD Review gate. |

## Blockers to clear

| Priority | Finding | Correction and proof |
|---|---|---|
| 1 | Constant Learning's documented CI candidate build runs from a push to main, where the production job can also run. [Current CI workflow](../../constant-learning/.github/workflows/ci-cd.yml#L3) · [Candidate task](features/helios-delivery/tasks/t4.md) | Define a verified staging-safe candidate producer and demonstrate that a staging build cannot queue a production write. Complete this before the first live staging rollout. |
| 2 | Durable execution, staging evidence and production promotion declare migration cards with no staged up/down SQL. [Execution T1](features/durable-execution/tasks/t1-persist-immutable-run-identity.md) · [Staging T1](features/staging-evidence/tasks/t1-store-a-pinned-staging-delivery-and-immutable-verdict.md) · [Production T2](features/production-promotion/tasks/t2.md) | Stage and link reversible inputs. Verify clean apply, rollback and a representative upgrade. |
| 3 | Olympus manifests point to changes that belong in Constant Learning or Helios, while the standard SDD runner resolves paths in one checkout. [Candidate task](features/helios-delivery/tasks/t4.md) · [Legacy delivery task](features/production-promotion/tasks/t5.md) | Add an executable task-to-repository handoff with base revision, worktree, path allowlist and verification commands. Keep live tasks explicitly gated. |
| 4 | CI produces provenance fields that the staging intake schema does not require. Observations can also outlive the candidate that originally occupied staging. [CI evidence](features/helios-delivery/contracts/delivery-evidence.md) · [Staging schema](features/staging-evidence/contracts/openapi.yaml) · [Staging data model](features/staging-evidence/data-model.md) | Separate strict authenticated intake from redacted projection. Reject missing provenance and test a different digest taking over during observation. |
| 5 | The pilot production approval requires staging evidence, while configurable target order can place production before staging. [Shared assumptions](implementation-plan.md#defaults-carried-into-specification) · [Production spec](features/production-promotion/spec.md) | Require compatible evidence ordering at validation. A production-only workflow requires its own defined verification contract. Test both outcomes. |
| 6 | Task start needs a configured base ref, but onboarding storage does not define persistence of that ref. A provisioned starter lacks a defined task/run identity for the staging evidence it promises to reuse. [Onboarding model](features/project-onboarding/data-model.md) · [Durable execution design](features/durable-execution/sad.md) · [Staging API](features/staging-evidence/contracts/openapi.yaml) | Store a canonical base ref or explicitly use the live default branch. For provisioning, define an idempotent starter task/run or an explicit alternate evidence origin and require a canonical ready verdict with a project-specific smoke profile and a complete observation window. |
| 7 | Root `npm test` expands only `*.test.js`; planned nested tests will not run unless invoked explicitly. Durable T1 owns an HTTP start acceptance criterion before its API task can satisfy it. [Package scripts](../package.json#L7) · [Execution test plan](features/durable-execution/test-plan.md) | Add exact per-task verification commands or include nested suites in the gate. Keep store uniqueness evidence in T1 and add end-to-end start validation to the authenticated API task. |

| 8 | Adapter tests cover capability discovery and result normalization, while the local project has an Infisical MCP registration. [Execution test plan](features/durable-execution/test-plan.md) · [Local project MCP config](../.mcp.json) | Add negative sentinel tests proving both worker processes cannot see ambient MCP, credentials or other worktrees and can use only the authorized task checkout and grants. Use synthetic sentinel data. |

## Safe starting point

The existing [read-only reconnaissance cards](agent-tasks.md) can run under current access constraints. Repair the minimum contracts and complete applicable SDD stage checks before dispatching implementation. Keep live Azure, Kubernetes, GitHub and Infisical authorization results distinct from task-definition quality.

## Remediation pass

The findings above remain the historical audit. This pass resolves their planning gaps as follows:

| Finding | Remediation |
|---|---|
| Unsafe live staging source | Constant Learning staging has a separately authorized non-main, build-only candidate route in the Helios delivery contract and exact negative tests. The workflow is not live yet. |
| Migration inputs | All six packages whose designs introduce SQLite tables now have staged up/down pairs and migration cards. The three additional persistent packages were discovered while rechecking the Data Model gate. |
| Cross-repo ownership and test entry points | The portable task resolver checks the expected repository identity, pinned revision and linked worktree before returning allowed paths and verification. Node's test gate includes nested unit files. [Dispatch guide](sdd-task-dispatch.md) |
| Provenance and observation | Strict authenticated CI intake differs from the redacted projection. Target revisions are opaque strings. Exact target generation, requested/observed digest and after-window evidence are necessary for the canonical ready verdict. |
| Promotion and starter rollout | Production in the pilot requires preceding staging evidence. A missing equivalent verification policy fails closed for production-only. A starter rollout reserves one Task/Run and consumes canonical ready evidence under its pinned smoke profile. |
| Run selection and adapter isolation | Import persists baseRef, Start resolves it afresh, and API acceptance includes idempotent Start. Both CLI adapters now have required negative isolation fixtures; containment is a dispatch precondition. |
| Formal SDD artifacts | Added project glossary, baseline architecture map and UI inventory; clarification records, UX flow, C4 views, sequences, coverage map, event contracts and API design reports supplement the affected packages. These are preparation and design evidence. |

The pilot still needs approved live identities and real staging bindings. Production remains a separately authorized rollout. Runtime implementation, post-implementation review and Ship are future stages. The task resolver is a preflight, and worker enforcement and isolated adapter execution remain explicit implementation tasks. [SDD operating guide](sdd-operating-guide.md)
