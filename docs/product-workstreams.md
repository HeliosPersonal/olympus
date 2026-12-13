# Full-product scope and preparation queue

The [PRD](prd.md), [target architecture](ad.md) and [product acceptance](product-acceptance.md) define the product. The workstreams describe the full product. Dispatch follows the [active implementation sequence](implementation-plan.md).

## Portfolio workstreams

| Workstream | Active design entry point | Product trace |
|---|---|---|
| W01 · Identity and workspace access | [Rust core](features/rust-core/sad.md) | PR-11, PR-13, PA-01 |
| W02 · Task workspace and evidence navigation | [Rust core](features/rust-core/sad.md), [portfolio task views](features/portfolio-expansion/tasks/t2.md) | PR-01, PR-04, PR-06, PR-12, PR-13, PA-03, PA-08 |
| W03 · Workflow authoring and agent policies | [Agent delivery](features/agent-delivery/sad.md), [workflow publication](features/portfolio-expansion/tasks/t3.md) | PR-03, PR-05, PR-06, PR-10, PR-13, PA-03, PA-04, PA-08 |
| W04 · Environment and integration administration | [Platform foundation](features/platform-foundation/sad.md), [portfolio integrations](features/portfolio-expansion/tasks/t7.md) | PR-01, PR-02, PR-03, PR-09, PA-02, PA-04, PA-10 |
| W05 · Operations and metrics | [Constant Learning PoC](features/constant-learning-poc/sad.md), [portfolio operations](features/portfolio-expansion/tasks/t8.md) | PR-07, PR-08, PR-12, PA-05–07, PA-09 |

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
- **Execution versioning.** Publish an immutable graph and effective configuration revision. Existing runs retain their graph, target order, artifact contracts and user-visible positions. Express rework only as a declared edge from a `gate` to an `agent` node with an iteration limit (ARCH-19). No other cycle can be published.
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

The earlier W01–W05 trackers and manifests are historical. The [active portfolio expansion tracker](features/portfolio-expansion/tasks/tracker.md) holds planning-only cards. Product release requires evidence for all applicable cases in [product acceptance](product-acceptance.md).
