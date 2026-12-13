# Full-product scope and preparation queue

The [PRD](prd.md), [target architecture](ad.md) and [product acceptance](product-acceptance.md) define the product. The seven feature bundles are the initial delivery slice. The assignments below close the scope they leave. They identify work to specify, design and decompose before dispatch. A planning assignment is eligible for one agent at a time under the [execution rules](implementation-plan.md#one-task-at-a-time).

## Portfolio workstreams

| Workstream | Outcome | Product trace | Upstream contract | Required result before implementation |
|---|---|---|---|---|
| W01 · [Identity and workspace access](features/workspace-identity/spec.md) | Google sign-in, explicit owner bootstrap, read-only observer role, session revocation and account settings. | PR-11, PR-13, PA-01 | Project scope rules in [onboarding](features/project-onboarding/sad.md), execution read/write [contracts](features/durable-execution/contracts/openapi.yaml). | Identity and session threat model, authorization matrix, login/revocation/observer sequences, redacted audit events, profile and error views, policy and browser tests. |
| W02 · [Task workspace and evidence navigation](features/task-workspace/spec.md) | Project portfolio, detailed intake with three modes, backlog, lifecycle actions, artifact history and direct links. | PR-01, PR-04, PR-06, PR-12, PR-13, PA-03, PA-08 | [Onboarding](features/project-onboarding/spec.md), [durable execution](features/durable-execution/spec.md), [incident triage](features/incident-triage/spec.md). | Canonical task state machine and edit/concurrency rules, link and breadcrumb map, role-scope test plan, migration for demo history, data and API contracts. |
| W03 · [Workflow authoring and agent policies](features/workflow-authoring/spec.md) | Visual graph editing, accessible reorder, versioned publish, stage selection, role-to-model assignments and budgets. | PR-03, PR-05, PR-06, PR-10, PR-13, PA-03, PA-04, PA-08 | [Durable run snapshots](features/durable-execution/sad.md) and [production authorization](features/production-promotion/sad.md). | Draft/publish schema, deterministic graph validation, configurable ordered target selection, runtime catalogue and policy contracts, UI states, keyboard and versioning tests. |
| W04 · [Environment and integration administration](features/environment-integrations/spec.md) | Manage project targets and cluster connections with capability probes. Support restricted in-cluster diagnostics and explicit Infisical secret operations. | PR-01, PR-02, PR-03, PR-09, PA-02, PA-04, PA-10 | [Helios delivery](features/helios-delivery/sad.md), [provisioning](features/project-provisioning/sad.md) and [ownership map](foundation/deployment-ownership.md). | Connection and binding contract, owner permissions, mutable resource reconciliation, environment deletion policy, write-scoped integration tests and an equivalent verification policy before production-only writes. |
| W05 · [Operations and metrics](features/operations-metrics/spec.md) | Multi-source environment status, attributable redacted evidence, cost and timing views, pilot-to-fleet rollout. | PR-07, PR-08, PR-12, PA-05–07, PA-09 | [Staging evidence](features/staging-evidence/sad.md), [production promotion](features/production-promotion/sad.md), [incident triage](features/incident-triage/sad.md). | Coverage roster, collector and ingestion contracts, spend/pricing model, tenant and retention policy, synthetic failures and reconciliation tests. |

## Workstream use cases and acceptance detail

### W01 · Identity and workspace access

- **Bootstrap and login.** Only a configured, verified Google identity can claim the first owner role. Match issuer and subject rather than relying on an email string. Reject a mismatched account, failed callback, or expired authorization request without changing roles. A second first-owner attempt cannot succeed concurrently.
- **Observer and revocation.** Every write checks current server-side authorization, including direct routes, settings changes, assignment, approval and integration actions. Test owner and observer against each operation and repeat after revocation. Use a browser-local locale preference for observers. The workspace and account administration stay read-only.
- **Settings.** Show identity, role, language, and current session in the user area. English is the default. Cover long names, localized labels, unavailable identity provider and missing configuration. Expired and revoked sessions return to sign-in while preserving the original safe return route.

### W02 · Task workspace and evidence navigation

- **Intake.** Quick mode captures outcome and project. Structured mode captures goal, expected behavior, constraints, acceptance examples and non-goals. Defect mode captures observed/expected behavior, affected version/environment, reproduction and redacted evidence. Drafts are revisable. Queueing and Start are explicit actor-scoped actions.
- **Lifecycle.** Use server commands for draft, backlog, start, blocked work, ready for release and completion. Durable run state stays separate from business task state. Editing a task during a live run creates a later revision without changing the execution snapshot. A repeated Start returns the authorized existing run or an actionable conflict.
- **Traceability.** Support project → task → run → step → attempt → evidence and candidate → environment → release → incident in both directions. Deep links re-resolve scope. An observer or stale URL cannot expose a cross-project record. Missing or revoked artifacts show a scoped error rather than a false pass.

### W03 · Workflow authoring and agent policies

- **Draft, validate, publish.** Keep canvas coordinates separate from dependency edges. Add developer, analysis, test, review, gate and delivery blocks with explicit compatible sockets. Reject illegal cycles, dangling edges, missing gates, unbound roles and target order incompatible with release policy. Keyboard actions provide equivalent insertion, movement and connection controls.
- **Execution versioning.** Publish an immutable graph and effective configuration revision. Existing runs retain their graph, target order, artifact contracts and user-visible positions. Reserve loop-like rework to the durable bounded attempt model rather than introducing a literal cycle in the publishable DAG.
- **Runtime selection.** Select an installed model per role on either Codex or Claude Code. Record capability detection, missing models, substitution policy and measured versus estimated spend before deciding rollout. A model change does not add Kubernetes or secret permission.

### W04 · Environment and integration administration

- **Environments.** Edit supported named environments and ordered subsets per project. Defaults are staging and production. A namespace is a target binding distinct from the project selector. Prevent deletion or rebind when a target is active or referenced unless a safe transition preserves historical evidence. Approval rules use the verified binding and policy. Changing a label or display class cannot downgrade a production binding.
- **Capabilities.** Separate display status, read-only probes and authorized writes. Use the existing GitHub repository identity, explicit Kubernetes target and identity, Infisical project/environment/path, and personal Azure backend identity. Use scoped long-lived configuration or short-lived access according to the provider contract and record only redacted metadata. A probe cannot prompt an agent to return credentials.
- **Production-only.** Preserve import, inspection and backlog support immediately. Before enabling a live production-only path, specify an equivalent verification source for the exact artifact, a version-bound manual approval, rollback evidence and tests that deny all legacy or direct bypasses.

### W05 · Operations and metrics

Eliminating the Grafana dependency is a [Phase 0 OpenObserve migration](foundation/openobserve.md). W05 consumes its new telemetry coverage and query contracts for Olympus views, incident evidence and metrics.

- **Source coverage.** Show evidence age and coverage by environment, service, node/workload, ingress and data store. Distinguish unhealthy, unknown, delayed and no-data windows. Scope findings by tenant, environment, release and service. Corroborate version before creating one linked remediation task.
- **Analysis.** Store redacted stack traces and structured evidence. Record competing hypotheses, confidence, confirmed facts and missing evidence explicitly. Verify that retries, reordering and momentary errors do not create duplicate incident tasks. Production changes start a separately authorized task.
- **Usage.** Capture provider, model, input/output token counts where supplied, start/end timestamps, attempt ordinal and cost source. Persist pricing revision used for estimates. Deduplicate repeated events, reconcile subtotals to task and project, and display absent usage separately from zero.

## Preparation assignments and dependency order

For each assignment, an agent writes the named artifacts, registers the feature only after its scope is agreed, and hands the dossier to a clean-context reviewer. Each dossier requires a spec, clarifications, applicability decisions, a target SAD and ADRs, runtime/UX flows, versioned data/API/events where relevant, screens, tests, and executable task manifest. Each acceptance criterion links to at least one runtime branch, test and task. Use evidence from pilot artifacts without abbreviating product requirements.

| Planned order | Assignment | Depends on | Completion record required |
|---|---|---|---|
| P01 | Specify and design identity and workspace access (W01). | PRD, AD, policy decisions for owner bootstrap and observer settings. | Identity and authorization contracts accepted and negative verification planned. |
| P02 | Specify and design task workspace (W02). | W01 access model, durable execution and incident link contracts. | State and navigation verified against three intake modes and every role. |
| P03 | Specify and design workflow authoring (W03). | W01 access, W02 task references, durable run snapshots and promotion policy. | Builder and versioned graph contract checked with concurrency, denial and accessibility cases. |
| P04 | Specify and design environment and integration administration (W04). | F04–F06, W01 access, onboarding/provisioning and release constraints. | Capability and isolation decisions cited, production-only equivalent policy specified or release explicitly blocked. |
| P05 | Specify and design operations and usage (W05). | Scoped evidence and metrics from initial staging, promotion, incident and durable execution packages. | Multi-source coverage and usage ownership, retention and test fixtures trace to product measures. |

The linked packages carry draft implementation cards, dependencies and trackers. The dispatch resolver assigns them planning-only routes pending required decisions and independent design acceptance. Product release requires evidence for all applicable cases in [product acceptance](product-acceptance.md).
