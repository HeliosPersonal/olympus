# Architecture slice — Portfolio features after the production-only proof

## Scope

Extend the verified core to existing and new projects, configurable workflow and release routes, and ongoing operations without changing the owner approval boundary.

[Target architecture](../../ad.md) and [owner decisions](../../architecture-decisions.md) govern storage, identity, access and deployment. This dossier records task boundaries and the proposed verification. Record the detailed implementation contract in its owning design or implementation card.

## Runtime boundaries

- **T1 Import existing repositories and review immutable target bindings.** Preview repository identity, canonical ref, target and cluster bindings, then persist an explicit owner-confirmed revision. Imports are idempotent and can represent production-only projects, existing resources, and unknown or conflicting bindings.
- **T2 Add scoped portfolio task and evidence views.** Open and triage tasks across projects. Show graph revision, evidence, finding ownership and checkpoint from the Rust API. An observer can browse redacted evidence without mutating tasks, and clients cannot cross project boundaries.
- **T3 Publish immutable workflow revisions from the visual builder.** The owner edits a draft in Olympus, validates graph edges, joins, role bindings and release dependencies, and publishes an immutable revision in PostgreSQL. Active runs retain their graph. An earlier revision can be reactivated for future runs. Export secret-free, versioned data. Validate that the only cycles are declared rework edges with an iteration limit, and offer keyboard equivalents for insertion, movement and connection.
- **T4 Edit independent branch, target and verification policies.** Expose versioned selections for project triggers, ordered environment chains, QA requirements and observation profiles. Accept staging-only, production-only and staging-plus-production, including development-to-staging and main-to-production. Reject unsupported policy, route cycles and any attempted removal of production approval. Manage the environment inventory, including a custom named environment. Block deleting or rebinding a referenced environment, and a label change never downgrades a production binding.
- **T5 Exercise isolated staging on a second project or synthetic target.** Prove explicitly authorized staging on a route with its own data, identity and telemetry. A development push or staging job cannot affect production. The independent proof path binds candidate and staging observations before any later production approval. Require a complete observation window, project E2E and denial when the generation changes during observation.
- **T6 Plan and reconcile provisioning of a new project.** Produce a versioned plan for repository, environment bindings, namespace policy and required integrations. Require the owner to confirm exact intended effects. Reconcile already-completed provider actions after interruption and avoid duplicating repositories or exposing credentials.
- **T7 Configure authenticated integrations and project capabilities.** Resolve project and environment grants for GitHub, Kubernetes, Infisical, workflow tools and telemetry. Keep owner/observer separate from machine authorization. Scope reference discovery and actions to the intended identity, record access outcomes, and deny cross-project and alternate-origin requests. Include the Azure backend, a scoped pod diagnostic and a synthetic-secret create, read, update and delete fixture. A grant for one integration never transfers to another.
- **T8 Aggregate redacted telemetry, incident evidence and model usage.** Use scoped OpenObserve projections for current health and incidents, separating facts, hypotheses and missing coverage. Track token, duration and cost by run and role, labelled as provider-reported, API-equivalent estimate, allocated subscription share or unknown without double count. Add a manually entered monthly infrastructure cost.
- **T9 Exercise portability checks and the Azure Blob migration path.** Validate backup and restore, independent worker scaling and portable workflow export. Rehearse copying private artifact payloads with stable IDs and checksums from Helios storage to Azure-compatible test storage. No live cloud writes or artifact migration under a draft.
- **T10 Validate the full-product exit criteria across two independent routes.** Run an existing and a newly provisioned project through at least two policy routes. Demonstrate role-separated work, stable workflow revisions, accessible views, verified evidence, contextual incidents, exact manual production approvals and recovery. Preserve intentional holds and record remaining product gaps.
- **T11 Serve the draft-scoped Olympus MCP server.** Expose an MCP server as a client of the Olympus API using dedicated, revocable and expiring Olympus API keys scoped to one project. Tools list the backlog, read task and run state, create draft tasks and return the next ready task. Deny missing, expired, revoked or cross-project keys. Suggestions become drafts only, and Start and every approval stay explicit owner actions (ARCH-21, ARCH-52).
- **T12 Publish role profiles and model settings.** Edit role profiles in the portal and publish them as immutable revisions with instructions, model, effort, tools and budget. Export them like workflows. A model change never adds a tool or permission, and the capability catalogue shows installed models.
- **T13 Manage account settings, language and sessions.** Show identity, role, language and current sessions. English is the default and the selected language persists. Expired or revoked sessions return to sign-in with a safe return route.
- **T14 Archive a project and remove its payloads.** Archive a project so it accepts no new runs. Revoke its GitHub, Infisical and cluster bindings before removing its artifact and transcript payloads by `project_id`. Retain the minimum execution history and audit record of the deletion, and reconcile completed removals after restore (ARCH-53).
- **T15 Onboard a second project end to end.** A newly provisioned small second project gets separate staging and production targets, its own candidate build contract, repository and App bindings, restricted release identities, Helios deploy routes, toolchain image and observation policy. One task reaches authorized staging verification and a separately approved production release without a change to the Olympus code. Bindings and grants of one project never work for the other (ARCH-51).
- **T16 Create and refine task drafts from free text.** Reuse the Rust task draft and revision model. Treat intake and refinement as asynchronous work scoped to the current project and draft. Apply validated agent output against the input revision and record the triggering reply, agent attribution and resulting changes. Bind the first interaction to agent-created question threads. Reuse the same revision rules when owner-initiated questions are added. See the [storage, worker, API and portal contract](free-text-intake.md).

## ADR index

| Record | Decision | Status |
|---|---|---|
| [0001](adr/0001-second-project-routes.md) | Provision a small second project with distinct staging and production | Accepted |
| [0002](adr/0002-mcp-api-keys.md) | Use dedicated Olympus API keys for the MCP client | Accepted |
| [0003](adr/0003-archive-and-delete-payloads.md) | Archive projects and remove payloads while retaining audit history | Accepted |

## Recovery

Reconcile external outcomes by stable identity before retry. Sleep, manual approval and blocked states retain their recorded reason. Old results cannot authorize newer revisions. Only an authorized card can change a live target.

[Test plan](test-plan.md) · [Task graph](tasks/_epic.md)
