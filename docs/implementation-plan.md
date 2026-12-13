# Olympus implementation sequence

Use this file to choose the next feature and to check prerequisites spanning repositories. Each feature's `tasks.json` handles dependencies inside that feature. Check the [current pre-implementation gate](pre-implementation.md) before dispatch. The [PRD](prd.md) owns product requirements and the [target architecture](ad.md) owns cross-feature design. The [full-product workstreams](product-workstreams.md) track requirements beyond the initial seven feature bundles.

## Start here

**Phase 0 comes first.** Adopt the organization naming and layout through [foundation cards](foundation/README.md), verify current dependencies and rehearse changes. Keep the first vertical delivery milestone within the full product roadmap.

1. Reuse prior access evidence and refresh only checks that affect the first staging deployment. Run the discovery cards in [agent-tasks.md](agent-tasks.md) in ID order and review their reports in R06.
2. Complete [Helios delivery](features/helios-delivery/tasks/tracker.md), then complete [Project onboarding](features/project-onboarding/tasks/tracker.md). Keep Helios and Constant Learning changes in their own repositories. Olympus holds the contracts and verification evidence.
3. Build [Durable execution](features/durable-execution/spec.md) against the onboarded project contract. Run both clients with the shared synthetic fixture before granting either client write access to an application repository.
4. Compose [Staging evidence](features/staging-evidence/spec.md) with the durable runner and the verified Helios staging route. The pilot milestone is one task whose CI, exact observed image digest, E2E and observation evidence can be inspected with the browser closed during execution.
5. Complete [Production promotion](features/production-promotion/spec.md), proving the denial path before any live promotion, then complete [Project provisioning](features/project-provisioning/spec.md), which reuses the staged delivery path.
6. Start [Incident triage](features/incident-triage/spec.md) with an authenticated recorded signal, a bounded evidence review and one linked backlog task. Observe its quality before expanding automatic handling beyond the pilot.

The [product preparation queue](product-workstreams.md#preparation-assignments-and-dependency-order) supplies the work beyond the pilot. Review P01–P05 in dependency order. A draft product manifest stays planning-only until its decisions, prerequisites and verification plan are accepted. Once eligible, register its execution class and continue through the same serial tracker.

## One task at a time

1. Use the same portfolio queue in Codex and Claude Code. In Phase 0 execute F01–F06, then [OpenObserve migration T1–T6](features/openobserve-migration/tasks/tracker.md). Continue with R01–R06 and the feature packages above after Phase 0 closes. Inside a package, use dependency order and pick the lowest numeric task ID among eligible cards. Identify a card by its package and ID because feature IDs repeat.
2. Before dispatch, read the current trackers, confirm there is no other active card, and record the selected card as `in_progress`. Keep test authoring, implementation and independent review on that one card until it closes. Use single-card dispatch even when SDD can run multiple cards.
3. If a mandatory prerequisite, check or approval is missing, record `blocked` with the specific blocker and the next step. Resume that same card when the blocker clears.
4. Record `done` immediately after the acceptance criteria and applicable mandatory gates pass and the required review is complete. Attach the outcome, evidence references, actual build and relevant test results for code changes, and any skipped checks with reasons. A skipped mandatory gate leaves the card `blocked`. Then select the next card. In the handoff, report the completed card and the next one.

Phase 0 and discovery record progress in their own tables. For a feature card, update both its `tasks.json` status and the matching `tasks/tracker.md` row together. Keep the tracker row linked to its evidence or blocker. Update the roadmap when a whole step meets its exit criteria. Existing work can be credited after its evidence is checked against the card.

## Repository lanes and baseline checks

| Repository | Existing seams to inspect first | Baseline verification |
|---|---|---|
| Olympus | `src/workflow/engine.js` owns the current simulated DAG; `src/server/portal-api.js` owns the local SQLite/API boundary; `src/workflow/runners.js` defines runtime presets; `src/main.jsx`, `src/ui/canvas.jsx`, `src/ui/operations.jsx` and `src/ui/panels.jsx` own current UI entry points. | `npm run build`, `npm test`, and the relevant Playwright suite (`npm run e2e` for the whole portal). |
| Helios | `terraform/`, the Azure backend declaration and existing `.github/workflows/deploy.yml`. | Formatting, validation, rendered manifests, and an authorized plan tied to the intended backend before applying. |
| Constant Learning | `k8s/overlays/`, `.github/workflows/ci-cd.yml`, deployment docs, application and Mini App test conventions. | Run its relevant build/tests, render the selected Kustomize overlay and separately record gated integration checks. |

Before implementation in any of these repositories, inspect its current status and instructions and take the task's base revision from that repo. Report actual build/test output and anything skipped. Changes spanning repos produce separate reviewable diffs with execution order recorded here.

## Shared contracts

| Concept | Stable inputs and identity | Authority |
|---|---|---|
| Project registration | Stable `projectId` and repository provider ID. V1 registers the whole repository. Preview records `discoverySha`. Environment inventory has its namespace and independent secret reference. | Olympus stores the registration. Helios owns deployable target state. |
| Workflow | Versioned DAG, ordered selected environments, role and runtime bindings, budget and stop policy. A run snapshots the workflow revision, selected configuration and `baseSourceSha`, freshly resolved from the configured ref when starting. | Olympus runner records durable state. The browser requests and observes. |
| Release target | `{projectId, environment, namespace, sourceSha, imageDigest}`. `sourceSha` identifies the commit that built the candidate image; it can differ from both discovery and run base. An immutable desired Git commit names the deployment intent. | Helios Git owns intent. GitHub Actions performs changes. |
| Delivery evidence | `{projectId, environment, desiredCommit, workflowRunId, observedDigest?, rollout, smoke}`. Verified rollout requires an observed digest. CI smoke reports workload readiness; Olympus records its learner journey independently. Olympus associates a task/run, verification evidence and observation window. | Evidence originating from CI and monitoring corroborates observed state. |
| Production approval | Project, production environment, exact source SHA and digest, staging evidence reference and desired revision. Changed evidence or version needs a new decision. | Owner approves. The delivery path enforces the decision. |
| Incident | Project, environment, service and fingerprint. Attach the observed digest when known, then correlate to a release. | Telemetry records the signal. Olympus deduplicates and links findings or backlog items. |

Use an idempotency key before crossing a write boundary and reconcile against the external resource before retrying an ambiguous outcome. Record reference IDs and redacted results. Store neither secret values nor local credentials in task packets, CI evidence or model logs. A missing permission, unknown ownership, uncertain rollout or absent evidence must be visible to the owner.

## Defaults carried into specification

These are reversible planning assumptions. Change them in the relevant feature design if test evidence warrants it.

- Keep staging and production available by default for new projects. Select any configured environment subset and order per workflow. Existing production-only projects require no artificial staging; promote them through a spec-defined substitute verification gate and explicit manual approval.
- In-scope findings may be retried once from a verified checkpoint if budget and permissions allow. Repeated, out-of-scope or production-impacting findings remain attached to the task and require owner decision before a change in scope. An observed regression after release can create one linked backlog item. Automatic release, rollback or deletion is excluded from triage.
- Prototype and fixtures can be implemented with local fakes. Live gates remain explicit. They include a working personal Azure identity before Terraform plan/apply, a dedicated Infisical staging environment and isolated bot/data before a Constant Learning smoke run, and negative evidence that all production entry points reject an unapproved version.
- Set one owner for every mutable file/path at a time. The portfolio queue serializes cards across repositories.

## Planning closure and live hold points

Use [SDD operating guide](sdd-operating-guide.md) for role separation and protected acceptance tests. The replayable task manifest is a planning input. The verified worktree, repository identity and per-task route are a separate execution prerequisite. See [task dispatch](sdd-task-dispatch.md).

| Audit boundary | Decision for implementation |
|---|---|
| Constant Learning staging candidate | Prove a non-main build-only workflow or entry point. Production permissions are excluded from the staging producer. |
| CI-to-Olympus evidence | Require authenticated producer provenance and exact target revision/digest. Issue a separately redacted read projection. Verify target generation at every observation boundary, including the final verdict. |
| Production ordering | In the Constant Learning pilot the matching staging evidence precedes production approval. A production-only workflow needs a separately specified and tested equivalent-verification policy before live production is allowed. |
| Import and first rollout | Persist the canonical execution branch during import. Provisioning assigns one idempotent starter task/run and consumes canonical evidence using the pinned smoke profile. |
| Portable runner isolation | Both adapters need negative sentinel tests and fail closed before dispatch when the isolated home, checkout or explicit capability boundary cannot be verified. |

The tests proving real worker containment and arbitrary live provider permissions are implementation and rollout gates. This planning pass supplies their acceptance criteria and fixtures. Model defaults stay advisory until the shared calibration passes.

## Assignment and escalation

Start with the exact Markdown file referenced by a feature's `tasks.json`. Business intent, acceptance tests and action boundaries are identical in both clients. Choose a runtime from what the local installation actually exposes, using [the routing policy](agent-tasks.md#model-routing). Put the role/tier outside the acceptance criteria using [task routing](task-routing.md). Each worker returns the same [evidence packet](task-execution-contract.md).

A straightforward docs or inspection task starts with Haiku or the appropriate small Codex model. A scoped code/test task starts with Sonnet or Sol. Terra is useful for visual checks. Use stronger independent judgment for authorization, migrations, incident ambiguity and approval enforcement. Escalate from a cheaper model when one focused retry leaves the evidence incomplete or an invariant is still in doubt. Preserve the same task and checkpoint. Record actual model, attempt count, latency, and provider cost or an explicitly marked estimate. Never drop a safety check to avoid an escalation.
