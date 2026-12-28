---
status: Draft
scope: Olympus product
updated_at: "2026-12-26"
target_surfaces: [web-frontend, backend-service, worker]
---

# Olympus target architecture

## 1. Introduction and goals

Olympus is the control plane for developing, delivering and operating the owner's projects on Helios. Import an existing repository or create a project from a starter. The owner selects a project, writes and starts a task, and can leave the browser. The service runs the configured lifecycle, records artifacts, verifies and observes staging, and requests owner approval for the exact production candidate. It observes approved releases and can create a linked backlog item from a verified incident.

The [product requirements](prd.md) define scope and user acceptance. The [baseline architecture map](architecture-map.md) describes the current prototype. This document describes the target. Feature SADs and their versioned contracts own detail. The [roadmap](roadmap.md) starts with Constant Learning. That pilot validates one delivery route on Helios. The product also supports multiple projects, independently registered environments, configurable workflows, provider interchangeability and portfolio operations.

The [owner-confirmed architecture decisions](architecture-decisions.md) take precedence over earlier feature-level technology assumptions. Reconcile affected SADs, contracts, migrations, tests and task cards before dispatch.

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
- A run pins the workflow revision, source and target bindings, model policy and budget. Claude Code is the release 1 client, and a later Codex adapter consumes the same task and evidence contract (ARCH-42). Each client launches with the same effective task scope for the chosen role.
- Olympus publishes and versions workflow graphs in PostgreSQL. The portal edits drafts, records an audit event on publication and exports secret-free definitions. Returning to an earlier graph affects future runs. Helios Git remains authoritative for declared deployment intent. [ARCH-14](architecture-decisions.md)
- Model access starts on the owner's Claude subscription through the official CLI. Codex follows after release 1. Each account has its own concurrency limit and quota parking. API-key accounts and a model gateway are later extensions. [ARCH-17](architecture-decisions.md#confirmations-from-2026-12-13)
- Olympus merges a verified pull request of a target project under the conditions of ARCH-42. The merge prepares a release candidate and approves nothing.
- The PoC uses Rust with Axum and Tokio, PostgreSQL for state and ready steps, and a Helios PVC for artifact files. React, Vite and HeroUI are retained with incremental TypeScript adoption. Choose later changes against measured needs and a separate migration decision.

## 3. Context and scope

```mermaid
C4Context
    title Olympus system context
    Person(owner, "Workspace owner", "Configures delivery and approves exact production candidates")
    Person(observer, "Observer", "Reads projects, tasks, metrics and evidence")
    System(olympus, "Olympus", "Portfolio control plane for development, delivery and operations")
    System_Ext(identity, "Helios Keycloak with Google sign-in", "Brokers human authentication and issues Olympus identity claims")
    System_Ext(github, "GitHub and GHCR", "Repositories, builds, images and protected workflows")
    System_Ext(helios, "Helios Kubernetes", "Isolated workload and agent execution targets")
    System_Ext(infisical, "Infisical", "Secrets and scoped machine identity")
    System_Ext(azure, "Azure Terraform backend", "Infrastructure state")
    System_Ext(telemetry, "Monitoring and OpenTelemetry", "Logs, metrics and traces by service and target")
    System_Ext(models, "Model providers", "Inference via the Claude Code adapter")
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

Constant Learning is production-only for the PoC. Validate the candidate via the agreed production-only verification policy and require owner approval. The [F01 inventory](foundation/inventory.md) records identifiers. The [F02 ownership map](foundation/deployment-ownership.md) identifies cross-repo dependencies and legacy paths capable of reaching production. The [F03 refactoring assessment](foundation/refactoring.md) records migration and fallback. Runtime permissions and workload occupancy were read on 2026-12-16 ([topology reconciliation](foundation/topology-reconciliation.md), section 12): the deploy runs as cluster administrator on runner `k3s-01`, `apps-production` has no Role, RoleBinding or ServiceAccount except `default`, and the namespace also holds Overflow objects and objects declared by no repository read (Secret `ibkr-basic-auth`, ConfigMaps `wisewizard-config-*`) beside Constant Learning.

Build the first delivery slice through the existing portal and the new Rust core (built and verified on fixtures; see the [project status](status.md)). Use a synthetic task to verify the whole flow before requesting live access. Expand workflow authoring and additional project routes only after the core flow has been exercised. [ARCH-12](architecture-decisions.md)

For the first live Constant Learning release, adopt the deployed target in place only after proving that its release identity cannot change neighboring resources in the shared namespace. If the check fails, move Constant Learning to an isolated namespace before enabling live writes. The legacy approval bypass must be closed in either case. [ARCH-13](architecture-decisions.md) As of 2026-12-16 the check fails: the release identity is cluster administrator and no identity limited to Constant Learning exists. In-place adoption therefore needs a new ServiceAccount, Role and RoleBinding for the Constant Learning objects and a deploy kubeconfig built from them. The choice between the shared and a dedicated namespace stays open until that restricted identity is shown to be denied on neighbors.

## 4. Solution strategy

| Area | Target direction |
|---|---|
| Portfolio and task UX · PR-01, PR-02, PR-04, PR-11, PR-13 | Server-owned project registration and task records with stable links among project, task, run, stage, attempt, artifact, release and incident. UI includes task creation modes, backlog, workflow editor, agent and model settings, audit, access, metrics and operations. Context links preserve project and target scope. |
| Workflow configuration · PR-03, PR-05 | Versioned graph of typed nodes (`agent`, `llm`, `gate`, `human`, `wait`, `join`, `operation`) whose only cycles are declared rework edges with an iteration limit. Builder connects, reorders and configures blocks and validates stage kind, required evidence, cycles, release order, roles, budgets and component compatibility before activation. Node placement is presentation data. Activation creates an immutable executable revision. |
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
        Container(portal, "Web portal", "React, Vite, HeroUI, incremental TypeScript", "Project views, workflow editor, tasks, audit and approvals")
        Container(api, "Control API", "Rust, Axum and Tokio", "Identity, project and task commands, projections, policies, producer intake")
        ContainerDb(store, "Control store and ready-step queue", "PostgreSQL", "Versioned configuration, runs, leases, evidence and approvals")
        Container(worker, "Execution and observation worker", "Rust and Tokio", "Job leases, gates, retries, evidence and observation")
        ContainerDb(artifacts, "Artifact file store", "Helios Kubernetes PVC", "PoC files accessed by stable artifact identity")
        Container(execution, "Scoped agent harness", "Claude Code adapter", "Isolated role-specific tool execution and normalized results")
        Container(bot, "Telegram gateway", "Rust", "Owner notifications and limited commands through the API")
        Container(migrate, "Migration and backup Jobs", "Rust and shell", "Locked schema migrations behind a verified backup")
    }
    System_Ext(provider, "GitHub, Helios and telemetry")
    Rel(owner, portal, "Configures and acts")
    Rel(observer, portal, "Reads redacted views")
    Rel(portal, api, "Authenticated commands and read projections")
    Rel(api, store, "Transactional policy and state")
    Rel(api, artifacts, "Stores and serves authorized artifacts")
    Rel(worker, store, "Claims work and persists progress")
    Rel(worker, execution, "Dispatches a scoped task packet")
    Rel(api, provider, "Authenticates integration actions and evidence")
    Rel(worker, provider, "Reconciles operations and reads observations")
    Rel(bot, api, "Reads decisions and sends commands")
    Rel(migrate, store, "Migrates and backs up")
```

API and orchestrator are separate processes built from one Rust workspace. Agent execution uses isolated Kubernetes Jobs. Integration adapters mediate GitHub, Kubernetes, Infisical, telemetry and any separately approved infrastructure operations. They resolve server-side identities from project and environment policy. The client calls the API for projections and commands. Current timer-driven prototype advancement and seeded demo events stay scoped to fixture mode.

| Solution architecture | Owns |
|---|---|
| [Rust architecture](features/rust-architecture/sad.md) | Crate layout, dependency rules and the architecture check |
| [CI pipeline](features/ci-pipeline/sad.md) | CI workflows, their conventions and owners |
| [Platform foundation](features/platform-foundation/sad.md) | Deployment target and rollout boundary, rollback rehearsal and OpenObserve migration |
| [Rust core](features/rust-core/sad.md) | Durable runs, PostgreSQL queue, identity, artifacts and typed UI connection |
| [Agent delivery](features/agent-delivery/sad.md) | Independent role execution, runtime adapters, scoped tools, evidence and rework |
| [Owner channel](features/owner-channel/sad.md) | Decision inbox, Telegram binding, polling gateway, bot commands and portal links for production decisions |
| [Constant Learning PoC](features/constant-learning-poc/sad.md) | Exact-image verification, approval, protected production delivery, rollback and observation |
| [Portfolio expansion](features/portfolio-expansion/sad.md) | Reviewed onboarding, provisioning, configurable workflows, integration and operations planning |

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

Before the build-only candidate, Olympus merges the verified pull request of the target project (ARCH-42); the diagram does not draw that step. The sequence shows a staging-to-production route. Branches or triggers are configurable by project. A staging-only run ends at the staging verdict. The Constant Learning production-only route tests the pinned source, starts the exact built image in a disposable test fixture, and verifies startup and the health response. It then waits for owner approval to deploy that same digest. For multiple configured environments, apply the selected workflow's explicit gates and show which evidence supports each transition. A blocked or stale stage stays visible with its reason and next permitted action.

On import, inspect a pinned discovery revision and present read-only previews before registration. On new-project creation, store a versioned plan and the owner's confirmation, then reconcile each provider operation by durable key. Track partial outcomes even if the workflow stalls. On incident intake, verify source and project scope, narrow to the exact release where possible, record competing explanations and link one backlog record per deduplication identity under the triage policy. An unresolved cause remains inconclusive.

Post-deployment monitoring starts automatically. Olympus can prepare a production rollback for a correlated regression, including its evidence and previously verified digest. Only explicit owner approval can dispatch it in the PoC. Incompatible migrations or an unverified rollback candidate block execution. [ARCH-11](architecture-decisions.md)

## 7. Deployment view

| Zone | Boundary and operating model |
|---|---|
| Olympus control plane | Runs in its own Kubernetes boundary on Helios. A dedicated Olympus database and application identity on the existing shared PostgreSQL instance own execution state and ready steps. Verify connection limits, migrations, an Olympus database restore, claim recovery and restart behavior before relying on live operations. |
| Remote portal access | Use Helios Cloudflare Tunnel and a default-deny Cloudflare Access policy. Verify denial for unauthorized users and alternative external origin routes. Olympus still uses Google sign-in via Keycloak and server-side authorization. Keep machine traffic and internal storage endpoints separate from the human access path. [ARCH-15](architecture-decisions.md) |
| Artifact storage | The PoC API stores files on a Helios PVC and resolves stable artifact IDs through PostgreSQL. Test persistence and restore. Azurite is used in compatibility tests. Azure Blob is the future migration target. |
| Agent execution | Pilot calibration can use local isolated fixtures. Live agent Jobs run in namespace `olympus-agents` on the existing single K3s node with a namespace quota, default-deny network policy and egress through an allowlisting proxy (ARCH-29, amended 2026-12-28). There is no dedicated agent node; the owner accepts that a container escape reaches the node that runs production. They use isolated jobs and workspaces, dedicated workload identity, bounded network/tool access and task-specific grants. Verify runtime isolation before dispatch privileges. Scope pod diagnostics to the assigned project and environment, with explicit escalation for additional resources. |
| App staging and production | Helios Git records declared intent and reviewable changes. GitHub workflows with separate identities apply the corresponding targets. Use explicit namespace, service account, network and secrets bindings. Preserve legacy production until positive and negative transition evidence passes. |
| Shared platform | Terraform state remains independently bound to Azure and managed through the infrastructure route. Application CI and agent identities do not share the Terraform apply identity. Database, queue, ingress, TLS and telemetry consumers remain explicit while namespace boundaries change. |
| External services | GitHub, GHCR, Infisical, Azure and model providers use scoped identities, authenticated transport and independently documented ownership. Access to an integration is separate from ability to mutate its resources. |

The Phase 0 layout and proposed repository rename are reviewed independently of provider identifiers and Terraform state keys. Keep the existing backend state address unless a separate migration is approved and rehearsed. A rollback restores the last verified binding and preserves operation and evidence history.

Phase 0 also moved fresh Helios telemetry to OpenObserve. Preserve Alloy during transfer. An externally observed heartbeat covers total node failure. Later Olympus monitoring consumes scoped evidence from the new backend. [OpenObserve migration plan](foundation/openobserve.md)

## 8. Crosscutting concepts

- **Human authentication and authorization.** Use Google sign-in brokered by Helios Keycloak. Verify the configured issuer and audience and map the Keycloak subject to an explicit Olympus membership. The account designated by the owner gets the administrator role. Readers have API-enforced read-only access plus redacted views. Revalidate project scope and actor role on each mutation, including deep links and direct API calls. Keep provider actions separate from human session roles.
- **Machine and integration authorization.** Separate discovery, agent, build, staging rollout, production rollout, evidence ingestion and infrastructure ownership. Permit secret reads or writes only in the explicitly configured Infisical project, environment, path and operation scope, whether dispatched through the integration or an MCP adapter. Use references in ordinary projections and artifacts. Audit the actor, scope and outcome without storing secret values. Never expose a shared cluster or cloud authority to a general-purpose agent.
- **Independent development and testing.** Pin the analyst's acceptance criteria for parallel Developer and QA work. Isolate worktrees and ownership of acceptance tests. Verify the exact implementation and test revisions together, and send evidenced findings to the appropriate role. Validate named branch, PR and CI operations against the current role and project scope. [ARCH-08](architecture-decisions.md)
- **Untrusted inputs.** Source trees, prompts, received telemetry and tool results are data. Validate schema and provenance. The execution policy owns egress, filesystem and command scope. Require negative sentinel checks from each client for ambient workspace files, credentials, MCP settings and unauthorized actions. Outside the assigned scope, fail closed and record the reason.
- **Durable operations.** Give each external side effect a stable operation key and expected resource/version before dispatch. Reconcile actual state after ambiguous responses. Replays return the original result only for the same authorized operation. A crash, duplicate indication, replaced deployment, exhausted budget or stale approval cannot advance a release accidentally. Keep prior attempts, checkpoint and evidence lineage.
- **Observability and cost.** Propagate identifiers for project, task, run, stage, attempt and deployment. Collect step durations, queue latency, model and token counts, provider cost, a labeled API-equivalent estimate or allocated subscription share, retries, stage outcomes and release/incident timelines. Redact structured logs and stack traces before exposing them or passing them to a model. Deduplication must preserve repeated-occurrence counts and first/last timestamps. Apply scoped log retention, and track observation freshness and gaps explicitly.
- **User experience.** Follow the [design system](design-system.md). Use English by default and route user-facing strings through the localization layer. Provide keyboard-operable graph controls, reduced-motion support, release context links and clear blocked, stale, permission-denied and empty states. Light theme is deferred.

## 9. Architecture decisions

| Decision status | Decision and authority |
|---|---|
| Owner-confirmed | Helios Git owns desired state. GitHub Actions applies it. A human production approval authorizes the exact version. Codex and Claude Code share the execution contract. Projects select environments independently. [Owner decision record](architecture-decisions.md) |
| Owner-confirmed PoC architecture | Rust, separate API and orchestrator, PostgreSQL state and queue, Helios artifact PVC, Azurite tests, Azure Blob migration target and incremental frontend TypeScript. [Decision record](architecture-decisions.md) |
| Owner-confirmed 2026-12-13, third round | Machine identities through GitHub OIDC, HMAC and attempt tokens (ARCH-30), daily local backups with RPO 24 hours and RTO 4 hours (ARCH-31), agent self-merge of fixture and metadata cards (ARCH-32) and release 1 scope (ARCH-33). |
| Owner-confirmed 2026-12-13, second round | One runtime interface with CLI adapters and `llm` steps (ARCH-16), typed workflow nodes with bounded rework (ARCH-19), PostgreSQL role profiles plus repository `AGENTS.md` (ARCH-20), MCP first (ARCH-21), OpenObserve agent traces (ARCH-22), GitHub App and pull request records (ARCH-23), Azure Blob after the PVC (ARCH-24), portal inbox and Telegram control (ARCH-25), one installation per owner (ARCH-28) and a dedicated agent node (ARCH-29, replaced on 2026-12-28 by agent Jobs on the existing node). |
| Owner-confirmed 2026-12-13 | Subscription-first model access through the official CLIs (ARCH-17). The PostgreSQL orchestrator specifies its primitives and proves them with fault injection, including early callbacks, Job reconciliation and in-flight upgrades (ARCH-18). |
| Design invariants | Transactional state and leases, exact evidence provenance, protected promotion claim, confirmed provisioning plans and incident deduplication. Earlier SQLite and Node implementation assumptions remain historical until affected dossiers are reconciled. |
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

Use [product acceptance](product-acceptance.md) and the active package test plans for exact assertions and thresholds. Observation windows, cost limits and infrastructure access enter through approved project policies. The architecture makes no unmeasured latency, uptime or capacity claim.

## 11. Risks and technical debt

| Risk or open question | Owner and due |
|---|---|
| Observed 2026-12-16: every push to Constant Learning `main` deploys to `apps-production` without approval (environment `production` had no protection or branch policy, `main` was unprotected, organization rulesets are unavailable on the Free plan). Since closed in part by the owner's interim gate of the same day (ARCH-35 ruling 1): a push still starts a deploy run, which now waits for the owner's approval. constant-learning-poc T13 retires the legacy path. The Overflow `production` environment is also unprotected. Overflow staging can reach a shared Terraform root or select the GitHub production environment. Dedicated build and staging paths need independent denial tests. | Delivery and infrastructure owners, before authorizing any pilot staging write. |
| Runner identity, production entry-point controls and Kubernetes permissions were observed on 2026-12-16: the runner is cluster administrator, the push-to-main bypass is open and Constant Learning has no staging target. Personal Azure backend identity and planner scope remain unverified. | Platform owner, during live access discovery before the Azure operation. |
| The production target bindings are recorded in the [topology reconciliation](foundation/topology-reconciliation.md) (sections 3 to 5 and 12). Constant Learning verification still needs an isolated test configuration. | Application and platform owners, before a live Constant Learning release. |
| The production-only PoC needs its approved verification policy, exact evidence linkage and negative tests of every production entry point. | Release owner, before the first live production-only workflow. |
| Portfolio-grade workflow builder, account and environment administration, agent cluster diagnostics, cost analytics and ongoing observability are described in the [product workstreams](product-workstreams.md). The draft packages need decision acceptance and independent pre-implementation verification. | Product and engineering leads, before assigning the affected product increment. |
| Earlier SQLite fixtures and local runner calibration do not establish PostgreSQL throughput, cluster job parity or multi-node recovery. | Platform lead, before live workload acceptance or multi-node rollout. |
| Subscription windows and weekly limits cap agent throughput. Parallel Developer and QA attempts on one account can exhaust it, so the runnable cap is set per provider account. | Owner, from agent-delivery measurements before live model jobs. |
| Agent Jobs share the single K3s node with production (ARCH-29, amended 2026-12-28). A container escape reaches production (accepted by the owner), and subscription concurrency is bounded by the `olympus-agents` quota on that node. | Platform owner, before raising the Job cap. |
| The Telegram bot becomes a control path into Olympus. A compromised Telegram account or bot token must not be able to release to production. | Owner. The bot cannot approve production or rollback (ARCH-25a), and the [Telegram control design](telegram-control.md) limits its other actions. |

## 12. Glossary

The [project-wide glossary](../CONTEXT.md) owns task, run, checkpoint, candidate, approval, release evidence, deployment target and incident terminology. Keep desired state (a versioned change in Helios Git), observed state (provider evidence from the deployed target) and project configuration (the scoped policy stored by Olympus) distinguishable in contracts and UI.
