---
status: Draft
scope: Olympus product
updated_at: "2026-12-12"
target_surfaces: [web-frontend, backend-service, worker]
---

# Olympus target architecture

## 1. Introduction and goals

Olympus is the control plane for developing, delivering and operating the owner's projects on Helios. Import an existing repository or create a project from a starter. The owner selects a project, writes and starts a task, and can leave the browser. The service runs the configured lifecycle, records artifacts, verifies and observes staging, and requests owner approval for the exact production candidate. It observes approved releases and can create a linked backlog item from a verified incident.

The [product requirements](prd.md) define scope and user acceptance. The [baseline architecture map](architecture-map.md) describes the current prototype. This document describes the target. Feature SADs and their versioned contracts own detail. The [roadmap](roadmap.md) starts with Constant Learning. That pilot validates one delivery route on Helios. The product also supports multiple projects, independently registered environments, configurable workflows, provider interchangeability and portfolio operations.

| Stakeholder | Architectural concern |
|---|---|
| Owner-administrator | Configure projects, models, environments and integrations. Start work, review findings and approve production with the authorized owner identity. |
| Observer | Inspect projects, tasks, workflows, releases and redacted metrics through read-only views. |
| Application and platform operators | Own deployment state and rollout policy, reconcile uncertain changes and control incident response. |
| Agent, CI and monitoring identities | Act only under explicit grants or authenticated producer contracts. |

## 2. Constraints

- One authenticated control plane registers project identity, run state, policy and evidence. Helios Git owns deployment intent, and GitHub Actions applies it. Application repos own code, workload and app-specific checks. Azure stores Terraform state. Infisical owns secrets.
- Environment inventory is per project. A workflow selects and orders configured targets. Staging and production are defaults for new projects. Identity, namespace, GitHub environment and Infisical path are separately recorded bindings. A production-only workflow requires equivalent verified pre-release evidence and explicit approval before a live deployment.
- The normal route has one owner action to start and one owner approval for production if selected. Agent output, smoke success and GitHub environment labels do not confer write authority. Every production write path must enforce the approval at its actual boundary.
- A run pins the workflow revision, source and target bindings, model policy and budget. Codex and Claude Code consume the same task and evidence contract. Each launches with the same effective task scope for the chosen role.
- The pilot uses the existing portal stack and transactional SQLite execution baseline. Dedicated distributed storage, horizontal schedulers and a runtime rewrite are possible future changes. Select them only against measured needs and a separate migration decision.

## 3. Context and scope

```mermaid
C4Context
    title Olympus system context
    Person(owner, "Workspace owner", "Configures delivery and approves exact production candidates")
    Person(observer, "Observer", "Reads projects, tasks, metrics and evidence")
    System(olympus, "Olympus", "Portfolio control plane for development, delivery and operations")
    System_Ext(identity, "Google identity provider", "Authenticates humans")
    System_Ext(github, "GitHub and GHCR", "Repositories, builds, images and protected workflows")
    System_Ext(helios, "Helios Kubernetes", "Isolated workload and agent execution targets")
    System_Ext(infisical, "Infisical", "Secrets and scoped machine identity")
    System_Ext(azure, "Azure Terraform backend", "Infrastructure state")
    System_Ext(telemetry, "Monitoring and OpenTelemetry", "Logs, metrics and traces by service and target")
    System_Ext(models, "Model providers", "Inference via Codex and Claude Code adapters")
    Rel(owner, olympus, "Configures, starts and approves")
    Rel(observer, olympus, "Reads scoped views")
    Rel(olympus, identity, "Establishes authenticated user sessions")
    Rel(olympus, github, "Reads repositories and requests authorized CI actions")
    Rel(github, helios, "Applies verified delivery intent")
    Rel(helios, infisical, "Resolves authorized workload secrets")
    Rel(github, azure, "Uses a distinct infrastructure identity for Terraform state")
    Rel(helios, telemetry, "Publishes workload signals")
    Rel(olympus, telemetry, "Reads scoped evidence")
    Rel(olympus, models, "Runs scoped agent stages")
```

In the first live slice, verify Constant Learning staging in a dedicated binding before enabling any new production path. The current [F01 inventory](foundation/inventory.md) records identifiers. The [F02 ownership map](foundation/deployment-ownership.md) identifies cross-repo dependencies and current staging paths capable of reaching production. The [F03 refactoring assessment](foundation/refactoring.md) records migration and fallback for those boundaries. Treat runtime permissions and workload occupancy as open until verified.

## 4. Solution strategy

| Area | Target direction |
|---|---|
| Portfolio and task UX · PR-01, PR-02, PR-04, PR-11, PR-13 | Server-owned project registration and task records with stable links among project, task, run, stage, attempt, artifact, release and incident. UI includes task creation modes, backlog, workflow editor, agent and model settings, audit, access, metrics and operations. Context links preserve project and target scope. |
| Workflow configuration · PR-03, PR-05 | Versioned typed DAG. Builder connects, reorders and configures blocks and validates stage kind, required evidence, cycles, release order, roles, budgets and component compatibility before activation. Node placement is presentation data. Activation creates an immutable executable revision. |
| Durable execution · PR-06 | Persist intent before dispatch. Lease jobs, append stage and attempt events, distinguish retryable failures and ambiguous side effects, and resume through verified checkpoints. The runner owns progression after the browser closes. |
| Agent roles · PR-09, PR-10 | Analyst produces requirements evidence, developer writes code, test author and tester produce independent verification, reviewer checks the diff and artifacts, and an evidence-grounded review role checks provenance and release readiness. Model and capability configuration is independent of task semantics. Deterministic policy and CI outcomes govern release gates. |
| Delivery · PR-07 | Separate a build-only producer from staging rollout. Correlate a build candidate to authenticated CI provenance. Deploy by immutable digest and verify the actual target generation. Combine CI evidence, project E2E and the complete observation window. |
| Operations · PR-08, PR-12 | Partition metrics and incidents by project, environment and service. Correlate evidence to a deployment before making a claim about a regression. Record confidence, supporting evidence and proposed changes. Separate incident triage from subsequent changes to code or infrastructure. |

## 5. Building block view

```mermaid
C4Container
    title Olympus logical containers
    Person(owner, "Workspace owner")
    Person(observer, "Observer")
    System_Boundary(olympus, "Olympus") {
        Container(portal, "Web portal", "React and HeroUI", "Project views, workflow editor, tasks, audit and approvals")
        Container(api, "Control API", "Node service", "Identity, project and task commands, projections, policies, producer intake")
        ContainerDb(store, "Control store", "SQLite pilot baseline", "Versioned configuration, runs, leases, evidence and approvals")
        Container(worker, "Execution and observation worker", "Server processes", "Job leases, gates, retries, evidence and observation")
        Container(execution, "Scoped agent harness", "Codex or Claude Code adapters", "Isolated role-specific tool execution and normalized results")
    }
    System_Ext(provider, "GitHub, Helios and telemetry")
    Rel(owner, portal, "Configures and acts")
    Rel(observer, portal, "Reads redacted views")
    Rel(portal, api, "Authenticated commands and read projections")
    Rel(api, store, "Transactional policy and state")
    Rel(worker, store, "Claims work and persists progress")
    Rel(worker, execution, "Dispatches a scoped task packet")
    Rel(api, provider, "Authenticates integration actions and evidence")
    Rel(worker, provider, "Reconciles operations and reads observations")
```

These are logical boundaries. The pilot may colocate the API, queue worker and store with an explicit execution boundary between the platform and agent harness. Integration adapters mediate GitHub, Kubernetes, Infisical, telemetry and any separately approved infrastructure operations. They resolve server-side identities from project and environment policy. The client calls the API for projections and commands. Current timer-driven prototype advancement and seeded demo events stay scoped to fixture mode.

| SAD and key ADR | Owns |
|---|---|
| [Helios delivery](features/helios-delivery/sad.md), [delivery boundary](features/helios-delivery/adr/0001-delivery-boundary.md) | Desired-state binding, staging isolation, CI candidate and rollout receipts |
| [Project onboarding](features/project-onboarding/sad.md), [review before registration](features/project-onboarding/adr/0001-use-read-only-review-before-local-registration.md) | Project discovery, verified repository identity, base ref and environment bindings |
| [Durable execution](features/durable-execution/sad.md), [SQLite execution](features/durable-execution/adr/0001.md) | Runs, attempts, budget and leases, checkpoint recovery, CLI protocol and security |
| [Staging evidence](features/staging-evidence/sad.md), [verdict strategy](features/staging-evidence/adr/0001.md) | Exact rollout generation, E2E and monitored verdict |
| [Production promotion](features/production-promotion/sad.md), [version-bound approval](features/production-promotion/adr/0001-delivery-boundary.md) | Approval authority, protected claim, promotion and production observation |
| [Project provisioning](features/project-provisioning/sad.md), [confirmed plans and idempotent steps](features/project-provisioning/adr/0001-use-confirmed-plans-with-durable-idempotent-steps.md) | Starter configuration and cross-provider resource creation, reconciliation and first rollout |
| [Incident triage](features/incident-triage/sad.md), [signal provenance and deduplication](features/incident-triage/adr/0001-verify-signal-provenance-and-deduplicate-by-stable-project-scoped-identity.md) | Correlated operational signals, scoped evidence, incident deduplication and backlog linkage |

## 6. Runtime view

```mermaid
sequenceDiagram
    actor Owner
    participant API as Olympus control plane
    participant Worker as Execution worker
    participant Agents as Scoped agent roles
    participant CI as Protected GitHub workflows
    participant Target as Helios and telemetry
    Owner->>API: Start backlog task against workflow revision
    API->>API: Authorize and persist run, source and target bindings
    Worker->>Agents: Request analysis, implementation and test artifacts
    Agents-->>Worker: Report bounded changes, tests and provenance
    Worker->>Agents: Dispatch independent review
    Agents-->>Worker: Return findings and evidence
    alt In-scope rework is allowed
        Worker->>Agents: Resume from verified checkpoint
        Agents-->>Worker: Return a new attempt and updated evidence
    end
    Worker->>CI: Request authorized build-only candidate
    CI-->>Worker: Return producer run, source SHA and immutable digest
    Worker->>CI: Reconcile desired staging revision and request rollout
    CI->>Target: Apply candidate to bound staging target
    Target-->>Worker: Return observed generation, E2E and time-window evidence
    Worker->>API: Record exact candidate verdict
    opt Production selected and applicable pre-release verification is complete
        Owner->>API: Approve exact promotion and evidence revision
        CI->>API: Authenticate and claim approved operation
        API-->>CI: Return bound production intent on successful claim
        CI->>Target: Deploy approved digest
        Target-->>Worker: Return bounded production observation
        Worker->>API: Record result and any correlated incident
    end
```

The sequence shows the pilot with staging before production. A staging-only run ends at the staging verdict. A production-only configuration stops before a production deployment until applicable substitute evidence has its own verified policy and the owner approves. For multiple configured environments, apply the selected workflow's explicit gates and show which evidence supports each transition. A blocked or stale stage stays visible with its reason and next permitted action.

On import, inspect a pinned discovery revision and present read-only previews before registration. On new-project creation, store a versioned plan and the owner's confirmation, then reconcile each provider operation by durable key. Track partial outcomes even if the workflow stalls. On incident intake, verify source and project scope, narrow to the exact release where possible, record competing explanations and link one backlog record per deduplication identity under the triage policy. An unresolved cause remains inconclusive.

## 7. Deployment view

| Zone | Boundary and operating model |
|---|---|
| Olympus control plane | Runs in its own Kubernetes boundary when deployed on Helios. Store run and audit state on persistent storage. Verify backup and restore, migrations, lease recovery and restart behavior before relying on live operations. Pilot SQLite remains a single authoritative store until scaling evidence warrants a change. |
| Agent execution | Pilot calibration can use local isolated fixtures. Cluster workers use isolated jobs and workspaces, dedicated workload identity, bounded network/tool access and task-specific grants. Verify runtime isolation before dispatch privileges. Scope pod diagnostics to the assigned project and environment, with explicit escalation for additional resources. |
| App staging and production | Helios Git records declared intent and reviewable changes. GitHub workflows with separate identities apply the corresponding targets. Use explicit namespace, service account, network and secrets bindings. Preserve legacy production until positive and negative transition evidence passes. |
| Shared platform | Terraform state remains independently bound to Azure and managed through the infrastructure route. Application CI and agent identities do not share the Terraform apply identity. Database, queue, ingress, TLS and telemetry consumers remain explicit while namespace boundaries change. |
| External services | GitHub, GHCR, Infisical, Azure and model providers use scoped identities, authenticated transport and independently documented ownership. Access to an integration is separate from ability to mutate its resources. |

The Phase 0 layout and proposed repository rename are reviewed independently of provider identifiers and Terraform state keys. Keep the existing backend state address unless a separate migration is approved and rehearsed. A rollback restores the last verified binding and preserves operation and evidence history.

Phase 0 also moves fresh Helios telemetry to OpenObserve. Preserve Alloy during transfer. An externally observed heartbeat covers total node failure. Later Olympus monitoring consumes scoped evidence from the new backend. [Migration dossier](features/openobserve-migration/sad.md)

## 8. Crosscutting concepts

- **Human authentication and authorization.** Map authenticated Google identities to explicit workspace memberships. The account designated by the owner gets the administrator role. Readers have API-enforced read-only access plus redacted views. Revalidate project scope and actor role on each mutation, including deep links and direct API calls. Keep provider actions separate from human session roles.
- **Machine and integration authorization.** Separate discovery, agent, build, staging rollout, production rollout, evidence ingestion and infrastructure ownership. Permit secret reads or writes only in the explicitly configured Infisical project, environment, path and operation scope, whether dispatched through the integration or an MCP adapter. Use references in ordinary projections and artifacts. Audit the actor, scope and outcome without storing secret values. Never expose a shared cluster or cloud authority to a general-purpose agent.
- **Untrusted inputs.** Source trees, prompts, received telemetry and tool results are data. Validate schema and provenance. The execution policy owns egress, filesystem and command scope. Require negative sentinel checks from each client for ambient workspace files, credentials, MCP settings and unauthorized actions. Outside the assigned scope, fail closed and record the reason.
- **Durable operations.** Give each external side effect a stable operation key and expected resource/version before dispatch. Reconcile actual state after ambiguous responses. Replays return the original result only for the same authorized operation. A crash, duplicate indication, replaced deployment, exhausted budget or stale approval cannot advance a release accidentally. Keep prior attempts, checkpoint and evidence lineage.
- **Observability and cost.** Propagate identifiers for project, task, run, stage, attempt and deployment. Collect step durations, queue latency, model and token counts, provider cost or labeled estimate, retries, stage outcomes and release/incident timelines. Redact structured logs and stack traces before exposing them or passing them to a model. Deduplication must preserve repeated-occurrence counts and first/last timestamps. Apply scoped log retention, and track observation freshness and gaps explicitly.
- **User experience.** Follow the [design system](design-system.md). Use English by default and route user-facing strings through the localization layer. Provide keyboard-operable graph controls, reduced-motion support, release context links and clear blocked, stale, permission-denied and empty states. Light theme is deferred.

## 9. Architecture decisions

| Decision status | Decision and authority |
|---|---|
| Owner-confirmed | Helios Git owns desired state. GitHub Actions applies it. A human production approval authorizes the exact version. Codex and Claude Code share the execution contract. Projects select environments independently. [Owner decision record](idea-brief.md) |
| Accepted pilot design | Transactional state and leases in SQLite, exact evidence provenance, protected promotion claim, confirmed provisioning plans and incident deduplication. Use the linked feature ADRs for rationale and limitations. |
| Product architecture proposal | Versioned typed workflow editing and observability projection, logical isolation between portal, agent workers and integrations, and cluster job execution topology. Product-specific implementation packages must validate these choices. |
| Deferred transition | Shared platform renaming, distributed execution store, broader model policies, expanded rollback automation and alternative GitOps controllers. Follow the [roadmap](roadmap.md) and Phase 0 cutover decision record. |

## 10. Quality requirements

| Scenario | Expected outcome | Verification gate |
|---|---|---|
| Browser closes after a valid task start. | Run progresses on the server and can be reopened with complete lineage. | End-to-end acceptance without browser-driven advancement. |
| Worker stops after a provider accepts a write. | Replacement worker reconciles the recorded operation before replay. Prior attempt evidence remains visible. | Kill-and-restart fixture with a duplicate write sentinel. |
| An observer or an unrelated project requests a mutation or evidence lookup. | No forbidden transition or cross-project evidence is exposed. | API denial tests and negative isolation fixtures on both runner clients. |
| Target generation changes during observation. | Verdict cannot certify the prior deployment using the replacement generation. | Deliberate target swap test around the observation boundary. |
| Unapproved or stale production candidate reaches a protected entry point. | Workflow refuses the production write. | Negative path through every production-capable entry point, including legacy paths. |
| Staging build or rollout requests production resources. | Call graph and identity deny the operation. | Trigger matrix, namespace and provider permission tests, plus a pinned staging run when separately authorized. |
| Telemetry is incomplete or incident cause is uncertain. | Evidence states uncertainty, and no unsupported release or incident claim is emitted. | Replay missing and stale telemetry, version mismatch and duplicates. |
| Token metering is unavailable or recomputed. | Cost is explicitly estimated or unknown and retries stay separately attributed. | Compare task totals against fixture attempts and provider receipts where present. |

Use the [feature traceability map](feature-flow-coverage.md) and feature test plans for exact assertions and thresholds. Observation windows, cost limits and infrastructure access enter through approved project policies. The architecture makes no unmeasured latency, uptime or capacity claim.

## 11. Risks and technical debt

| Risk or open question | Owner and due |
|---|---|
| Constant Learning main builds can enqueue production. Overflow staging can reach a shared Terraform root or select the GitHub production environment. Dedicated build and staging paths need independent denial tests. | Delivery and infrastructure owners, before authorizing any pilot staging write. |
| Personal Azure backend identity and planner scope, production entry-point controls, runner identity and staging Kubernetes permissions remain unverified. | Platform owner, during live access discovery before the corresponding operation. |
| Constant Learning isolated bot, data, secret binding, DNS/TLS and observed staging route require authoritative verification. | Application and platform owners, before live staging. |
| Production-only projects need an equivalent verification policy and tests. The pilot only proves the staging-backed policy. | Release owner, before the first live production-only workflow. |
| Portfolio-grade workflow builder, account and environment administration, agent cluster diagnostics, cost analytics and ongoing observability are described in the [product workstreams](product-workstreams.md). The draft packages need decision acceptance and independent pre-implementation verification. | Product and engineering leads, before assigning the affected product increment. |
| Pilot use of SQLite and local runner calibration does not establish multi-node scaling, cluster job parity or recovery characteristics for the product. | Platform lead, before later scale commitments or distributed execution. |

## 12. Glossary

The [project-wide glossary](../CONTEXT.md) owns task, run, checkpoint, candidate, approval, release evidence, deployment target and incident terminology. Keep desired state (a versioned change in Helios Git), observed state (provider evidence from the deployed target) and project configuration (the scoped policy stored by Olympus) distinguishable in contracts and UI.
