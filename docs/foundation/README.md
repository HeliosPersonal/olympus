# Phase 0 — Portfolio foundation before the pilot

Olympus is a product for developing, releasing and maintaining personal projects. The Constant Learning pilot is the first vertical delivery milestone. Before live rollout, establish the portfolio conventions and separate app delivery from the shared platform.

## Naming proposal

The staging examples below (`.../environments/staging/`, `constant-learning-staging`, `examples/targets.json`) illustrate the convention for a project that has a staging target. Constant Learning has none: the [topology reconciliation](topology-reconciliation.md) records a production-only route and no object in `apps-staging`.

The GitHub organization inventory currently shows `constant-learning`, `infrastructure-helios`, `jobhunter`, `olympus`, `overflow`, `sentra` and `wisewizard`. The current infrastructure repository mixes a category with a proper name. Keep the two concepts separate where we can:

| Concept | Proposed convention | Example |
|---|---|---|
| Application repository and local checkout | Product slug in lowercase kebab case; same slug where practical | `olympus`, `constant-learning` |
| Shared deployment state repository | One clear organizational repository name | `infrastructure` is the proposed target; repo remains `infrastructure-helios` until the dependency inventory and rename decision |
| Cluster | Stable instance name independent of the repo name | `helios` |
| Desired-state registration | Fixed project/environment layout | `projects/constant-learning/environments/staging/` |
| Cluster-wide infrastructure | Explicit cluster instance under shared platform configuration | `platform/clusters/helios/` |
| Kubernetes target | Stable, explicit namespace binding in Helios; target name normally follows project and environment | `constant-learning-staging` |
| Infisical and infrastructure state | Explicit per-project environment/path reference and explicit backend key ownership | Do not derive secret location or move Terraform state from a repository rename |

Names above are proposed for the migration plan. Existing GitHub URLs, Terraform addresses and state keys, routes, kube contexts and secret bindings remain independently versioned identity. Discovery and compatibility testing come before any rename. When the evidence can show the change is reversible and worthwhile, ask the owner to approve only that consequential rename.

## Foundation work cards

F01–F04 are completed preparation evidence. The [platform foundation tracker](../features/platform-foundation/tasks/tracker.md) owns the scoped Constant Learning route, rehearsals and OpenObserve work.

| ID | Assignment | Repository / role | Acceptance and stop condition |
|---|---|---|---|
| F01 | Inventory project identifiers and references | All three local repositories; Explorer / fast | Map canonical GitHub repository, checkout, CI paths, image path, cluster and environment names. Record file references and unknowns. Read-only. |
| F02 | Map infrastructure, deployment and state ownership | Helios, Constant Learning and Overflow; Explorer / fast then infrastructure reviewer | List current Terraform backend and resource addresses, deploy triggers, namespace bindings, shared services and ownership. Flag any staging path that can queue production. No state values or live writes. |
| F03 | Identify refactoring candidates and compatibility risks | Helios, Constant Learning and Olympus; architect / balanced | Classify each current coupling as retain, move behind a boundary or remove. Identify migration and fallback for routes, release evidence, workflow configuration and hardcoded demo assumptions. |
| F04 | Define the organization layout and verify naming rules | Olympus planning plus Helios; implementer / balanced and independent reviewer | Specify the standard paths and validate representative repository and environment descriptors. Produce an old-to-new mapping, a documented exception path and a decision packet for any remote rename. No remote rename in this card. |

### Progress

| Card | Status | Evidence or blocker |
|---|---|---|
| F01 | done | [Identifier inventory](inventory.md). GitHub metadata checked, tracked-source review passed, and no application code changed. |
| F02 | done | [Deployment and Terraform ownership](deployment-ownership.md). Independent review passed. Overflow staging can select GitHub production for Terraform or apply changes across both namespaces. Live state, permission and deployment checks were outside scope. |
| F03 | done | [Refactoring candidates and compatibility risks](refactoring.md). Independent review passed, 27 report links validated, and 3 of 3 route tests passed. |
| F04 | done | [Layout and rename decision packet](layout.md). Independent check covered two fixture descriptors, three bindings, and 12 negative cases. Explicit workflow paths complement the three pinned refs. No remote rename or live operation. |

Use the [shared completion rules](../implementation-plan.md#one-task-at-a-time). Exit Phase 0 when there is a reusable layout, a verified inventory, a reviewed separation between shared platform ownership and app releases, and a completed OpenObserve cutover with verified collection, alerts and rollback. Any staging or production changes require their task-specific authorization. The subsequent pilot wave enables the application delivery path.

## Autonomous delivery definition

A standard authorized task has one human action to start it from the backlog. From there the server-owned coordinator advances the configured workflow without a click between steps. Analysis and implementation, independent test authoring/review, CI and the selected project verification path produce artifacts bound to a single run and candidate. For Constant Learning, verify the built image in a disposable fixture without a standing staging environment. An in-budget, in-scope finding can return to an agent with its checkpoint. Missing access, ambiguous external effects, exhausted budget or missing evidence lead to a visible blocked state.

Owner approval is a production boundary, not a staging step. After an approved production deployment, observation and incident linking run automatically under policy. An incident write may create one backlog item. A fresh production mutation or rollback still needs its own authority.

[Rust core](../features/rust-core/spec.md) · [Agent delivery](../features/agent-delivery/spec.md) · [Constant Learning PoC](../features/constant-learning-poc/spec.md)

- [Observability standard](observability-standard.md) — logs, traces and metrics contract for every solution.
