---
status: Proposed
scope: Olympus product and PoC plan
updated_at: "2026-12-13"
---

# Architecture and planning review — before implementation

This review is a critical pass over the whole planning set ([PRD](prd.md), [target AD](ad.md), [ARCH-01–15](architecture-decisions.md), [roadmap](roadmap.md), [implementation plan](implementation-plan.md) and 13 feature dossiers). It was written from the perspective of a team building AI agent platforms. It treats the existing documents as input, not as fixed truth. Every proposal here is **Proposed** until the owner accepts it. The open questions are listed in §9.

## 1. Verdict in ten lines

1. **Delivery safety is designed well. The agentic core is underspecified.** The docs carefully model exact digests, approvals, fencing and evidence. The part that makes Olympus an *AI* platform is thin: agent runtime, model access abstraction, prompts and agent definitions, loops, human input, evals, per-call tracing and the conversational assistant.
2. **The plan proves the least novel part first.** Phase 0 renames, Helios refactoring, OpenObserve migration and Constant Learning production delivery all block the first agent run. *Owner decision 2026-12-13: keep the ARCH-12 order.* Consequence: the ARCH-12 slice must itself contain the agentic essentials (labelled usage and cost, per-turn trace, rework loop, decision inbox, quota handling). Otherwise the first release proves delivery but not the agent platform.
3. **Owner decisions are not propagated.** ARCH-01–15 supersede the dossiers, but no dossier is reconciled yet. All 11 staged migrations use the SQLite dialect. Six SADs still name Node and SQLite. Identity still uses direct Google OAuth. Production promotion cannot store a production-only approval (`staging_evidence_id NOT NULL`).
4. **The core data model is fragmented.** The same concepts have different names and types across dossiers: step/node/stage, attempt identity, workflow revision as TEXT vs INTEGER, 3 idempotency schemes, 4 event tables, TEXT vs INTEGER timestamps, and inconsistent tenancy keys. One canonical core model is needed before any SQL is written (§6).
5. **The orchestrator is specified at a tenth of its real scope.** ARCH-03 (own PostgreSQL orchestrator, owner reconfirmed) needs timers, signals, human waits, retries, heartbeats, cancellation, quota parking and versioning, not only claims and leases. Write a kernel spec from proven patterns first (§4.2).
6. **Rust for the control plane (ARCH-01) — owner reconfirmed 2026-12-13.** The agent CLIs (Claude Code, Codex) run as processes inside the Job container, so Rust is not blocked by the TypeScript-first SDK ecosystem. Adapters wrap CLI JSON event streams instead of SDK calls.
7. **Model access must be an abstraction, not a CLI enum.** The owner starts on Claude and Codex subscriptions (decision 2026-12-13). That makes quota windows, credential handling and estimated cost first-class concerns. API keys and a gateway are a later extension (§4.3).
8. **Make the PR a first-class entity.** Cost per PR, review loops, merge conflicts between parallel tasks and GitHub App credentials are all missing (§4.7).
9. **Add the "Project assistant" and an Olympus MCP server.** This is the owner's main interaction model: "tell the assistant what to change and watch it go through the backlog". It is absent from the PRD today (§4.5).
10. **Reduce the ceremony.** The docs are scaled like a multi-team regulated platform: 13 dossiers, 97 cards, 56 tables, ~13.6k lines, and one owner. Freeze the dossiers as reference material. Rebuild a thin core spec around a walking skeleton (§8).

## 2. Vision vs. current plan

The owner's stated goal is that one task can go from a conversational idea to production through an AI-run, visualized and configurable workflow. The owner sees where each task is, what happens next, what it costs and where a human decision is needed. The runtime under the workflow is model- and vendor-agnostic.

| Capability the vision needs | Where the docs are today |
|---|---|
| Conversational intake: "redo the login form", then the assistant drafts the task, decomposes it and queues it | Not in PRD. PR-04 has form-based intake only. |
| Visual, configurable agent workflow with loops (dev → review → rework), conditions, parallel branches, human steps | PR-05 is a DAG. Loops are deliberately excluded (`workflow-authoring/clarifications.md:5`). No condition, human-input, timer or sub-workflow node. |
| Vendor-agnostic agent runtime | Contract is neutral, but configuration is `runtime: codex\|claude-code` (`workflow-authoring/contracts/openapi.yaml:834`). New providers are out of scope (`workflow-authoring/spec.md:14`). |
| Cost per task / per run / per PR, measured | Usage is an attempt-level rollup reported by the CLI. There is no PR entity, no pricing catalogue, and no cache or reasoning tokens. |
| Live view of runs: which step, which agent, what it is doing | Projection of step status only. No per-LLM-call or tool-call stream. |
| Quality control of agents over time | One-off "pilot calibration". No eval suite. |
| AI-assisted operation of the platform itself | Absent. |
| Safe delivery, exact-candidate approval, incident → backlog | Very detailed: the strongest part of the docs. |

The imbalance is the main finding. The architecture is a careful **CD control plane with agents attached**. The product the owner describes is an **agent orchestration platform that also does CD**.

## 3. Assessment of existing decisions

| Decision | Verdict | Reasoning |
|---|---|---|
| ARCH-01 Rust / Axum / Tokio | **Owner reconfirmed 2026-12-13.** Original review note kept for the record: | The bottleneck is LLM latency, not CPU. The libraries we need first are TypeScript/Python-first: Claude Agent SDK, Codex SDK, OpenAI Agents SDK, MCP SDKs and mature durable-execution SDKs. The UI is React, so TypeScript end-to-end gives shared types (OpenAPI/zod) and one toolchain for agents that write the code. If Rust is a firm preference, keep it for the API/orchestrator and run the **agent harness** inside Jobs in TypeScript anyway, because the harness is a separate container. Resolved: Rust; with subscription mode the adapters wrap the official CLIs, so SDK availability no longer matters (§4.3). |
| ARCH-02 separate API and orchestrator, agents in K8s Jobs | **Keep, with changes** | The right shape. Add: Job RBAC for the orchestrator, a ResourceQuota/PriorityClass so agent builds cannot starve production workloads on the **single-node** K3s, and an egress allowlist (§4.8). Consider a separate node or a local runner for agent Jobs. |
| ARCH-03 PostgreSQL as state store **and** ready-step queue; no Temporal | **Owner reconfirmed 2026-12-13; add a kernel spec** | Legitimate with proven patterns. The scope is much larger than the dossiers describe. See §4.2. |
| ARCH-04 React + Vite + HeroUI, incremental TypeScript | **Keep, accelerate** | Start new code in TypeScript. Generate the API client from OpenAPI. React Flow (`@xyflow/react`) is a good fit for the run/graph view. |
| ARCH-05 artifacts on Helios PVC, Azure Blob later | **Change** | This means two implementations plus a migration. Code artifacts live in Git anyway. The rest (transcripts, logs, reports, screenshots) fits an object store from day one. Use the S3/Blob interface now and point it at Azure Blob directly. If a cluster-local store is needed, use an S3-compatible service. Jobs upload via pre-signed URLs, so no shared volume is needed. |
| ARCH-06 dedicated DB on the shared Helios PostgreSQL | **Keep** | Add a backup policy: scheduled dumps or WAL archiving to Azure Blob, with a stated RPO/RTO and a tested restore. Olympus manages Helios but must not be the only way to repair Helios. Keep a documented break-glass path. |
| ARCH-07 Google via Helios Keycloak | **Keep, simplify around it** | Reasonable because Keycloak already exists. Missing: machine/API access for the owner's own tools (CLI, MCP, scripts), through Keycloak service clients or personal API tokens. Also missing: a webhook ingress path that bypasses Cloudflare Access but verifies signatures. |
| ARCH-08 Developer and QA in parallel | **Keep, model it** | A good practice. It contradicts the current "test author first, then implementer" contract (`task-execution-contract.md:32`) and "one lease per run" (`durable-execution/spec.md:140`). The schema has no per-role branch/commit pairing. |
| ARCH-09/10 production-only Constant Learning, disposable verification | **Keep as the delivery pilot** | Not the first milestone (§8). No table holds ARCH-10 evidence. Promotion requires staging evidence in SQL. |
| ARCH-11 owner-approved rollback | **Keep** | Unmodelled: no rollback entity, no previous-digest lookup, no approval path (`production-promotion/spec.md:27` lists rollback as out of scope). |
| ARCH-12 one end-to-end production slice first | **Owner reconfirmed 2026-12-13** | The reorder in §8 was rejected. Include the agentic essentials (§4.3, §4.6, §4.9 and the rework loop) inside the slice. |
| ARCH-13 adopt CL deployment in place | **Keep** | It is a delivery-lane concern and does not block the agent loop. |
| ARCH-14 workflows authored in Olympus, immutable revisions in PostgreSQL | **Keep, extend** | Add a typed node taxonomy and bounded loops (§4.1). Also version **agent definitions and prompts** the same way and pin them in runs (§4.4). |
| ARCH-15 Cloudflare Tunnel + Access | **Keep** | Add a separate hostname or path policy for GitHub webhooks, CI evidence and OpenObserve alerts. Use HMAC/OIDC verification instead of Access. |
| Infisical for secrets | **Keep** | Fine for workload secrets. Agents should normally receive **no** Infisical access. They get short-lived GitHub tokens and only the model credential their ProviderAccount requires (§4.3, §4.8). |
| OpenObserve (Phase 0) | **Keep** | It is OTel-native and fits LLM tracing via OpenTelemetry GenAI conventions. Define the alert → Olympus signal webhook. That path is unwired today. |
| GitHub Actions applies Helios desired state | **Keep for now** | Staging/production evidence needs "observed generation and digest". A GitOps controller (Argo CD/Flux) provides observed sync state natively. Revisit when delivery evidence is implemented. |
| Serial single-card queue, separate RED/GREEN agents | **Relax** | Sensible for safety-critical cards. As a global rule for 97 cards it makes delivery very slow. Allow parallel lanes for cards with disjoint file ownership. |

## 4. Missing capabilities

### 4.1 Workflow semantics for agentic work

Agentic workflows are mostly loops with gates, not straight DAGs. Proposed node taxonomy:

| Node kind | Purpose | Examples |
|---|---|---|
| `agent` | Long-running coding agent in an isolated workspace | developer, QA, reviewer, fixer |
| `llm` | Single structured model call, no workspace (headless CLI in subscription mode, §4.3) | classify, summarize, plan, triage, judge |
| `tool` | Deterministic step | run CI, lint, open PR, merge, build image |
| `gate` | Predicate over recorded evidence; no side effects | tests green, review score ≥ threshold, budget left |
| `human` | Approval, choice or free-text input with timeout and escalation | clarification, production approval, scope change |
| `wait` | Timer or external event | CI webhook, observation window |
| `map` / `join` | Dynamic fan-out over a list produced earlier, and fan-in | one subtask per item of a decomposition |
| `subflow` | Call a published workflow revision | reusable "implement + review" block |

Edges carry `on: success | failure | condition(expr)`. Replace "no cycles" with **bounded back-edges only**: a declared loop with `max_iterations`, a budget share and an exit gate. The canvas shows it as a cycle with an iteration counter. It is still statically validatable because every cycle must contain a counted back-edge. Every node has `timeout`, `retry` (count, backoff, retryable error classes) and `on_timeout`. Run actions: pause, resume, cancel (with defined Job termination), retry-from-node, skip-with-reason.

### 4.2 Durable execution engine

Requirements the graph imposes: waits of hours to days on humans and CI, durable timers, signals (approval, webhook), heartbeats from long agent Jobs, cancellation, retries with backoff, exactly-once external effects, versioned workflow revisions alongside in-flight runs, and parking on subscription quota exhaustion (§4.3).

**Owner decision 2026-12-13: Rust + PostgreSQL with an own orchestrator (ARCH-01–03), built only from proven components and well-known patterns.** A self-built orchestrator on PostgreSQL is legitimate. The risk is not PostgreSQL. The risk is that the dossiers specify only claims and leases, roughly a tenth of what the orchestrator must do. First write an **orchestrator kernel spec** with a closed set of primitives, each with its table, invariants and fault-injection tests (kill the orchestrator or worker after every step):

| Primitive | Olympus example | Established pattern |
|---|---|---|
| Ready queue and claims | Next node is ready | PostgreSQL `SELECT … FOR UPDATE SKIP LOCKED` queue, the pattern behind Que, Oban, River, Graphile Worker and Rails Solid Queue |
| Stale-worker protection | Old worker wakes up after its lease expired | Fencing token (monotonic epoch per attempt) checked on every write |
| Durable timers | Observation window, approval timeout, retry backoff, quota reset | `timers(due_at)` table drained by the same claim loop |
| Signals and correlation | CI webhook, owner approval, clarification answer | Inbox table with idempotent receive by correlation ID. Handles a signal that arrives before the node waits. |
| Human waits | Run parked for days | Node state `waiting` with no lease held |
| Heartbeats | 40-minute agent Job | Harness heartbeat plus a Kubernetes watch/reconcile loop (controller pattern). Separates a dead Job from a slow one. |
| Cancellation | Owner cancels a run | Cancel flag, Job deletion with grace period, partial results recorded |
| Parallel branches and join | Developer ∥ QA | Explicit join policy (all / any / fail-fast) |
| Bounded loops | Review → rework | Iteration counter and budget share per back-edge |
| Retries | Transient provider error | Error classes, exponential backoff with jitter, maximum attempts |
| External operations | Open PR, dispatch CI | Transactional outbox, idempotency keys (Stripe pattern), reconcile-before-retry; many operations per attempt |
| State machines | Run, node, attempt, task | Status enums plus an allowed-transition table enforced in one place |
| Versioning | Run on v3 while v4 is published; orchestrator upgrade mid-run | Pinned revision; interpreter-version field per run |
| Engine health | Stuck runs, queue lag | Metrics and an alert per primitive |

Proven building blocks only: Tokio, Axum, `sqlx`, and `kube-rs` (the standard Rust Kubernetes client, a CNCF project). Niche job-queue crates are excluded; the queue is about two hundred lines of SQL plus a claim loop and is owned by Olympus.

**Considered and rejected for now: Restate.** It is a durable-execution server written in Rust with a Rust SDK. Services register handlers, and Restate journals every step, timer and call in its own replicated log so that a handler resumes from the journal after a crash. It provides most of the primitives above out of the box. Rejected because it is young (founded 2023), has a comparatively small community, is licensed under BSL 1.1 rather than open source, and keeps state in its own store outside PostgreSQL, which would need its own backup and restore. Temporal is the proven engine in this category, but its Rust SDK is not a supported SDK, so it conflicts with ARCH-01. Revisit only if the kernel spec turns out too large.

PostgreSQL remains the single system of record for Olympus entities, execution state and read models.

### 4.3 Model access: subscription-first, API keys as an extension

**Owner decision 2026-12-13:** start with Claude and ChatGPT/Codex **subscriptions**. Design the abstraction so that API-key billing, and later a gateway, can be added without schema changes.

Rules that follow from provider terms (verify current terms before the pilot; summarised from public sources on 2026-12-13):

- Automate only through the **official clients**: `claude -p` (headless Claude Code) and `codex exec`. Never extract a subscription OAuth token for direct API calls, a proxy or a third-party harness. Do not use the Claude Agent SDK with subscription credentials for this product; Anthropic directs products built on the Agent SDK to API keys.
- One owner, one subscription per provider, no pooling, no use on behalf of other users. If Olympus is ever offered to others, API keys become mandatory.
- Prefer bounded, resumable sessions and paced concurrency over always-on parallel agents. Continuous parallel use is a grey zone for anti-abuse systems.

Design consequences:

| Concern | Design |
|---|---|
| Provider account | `ProviderAccount {provider, billing_mode: subscription \| api_key, credential_ref (Infisical path), max_concurrent_sessions, quota_policy}`. AgentProfiles reference an account pool, not a provider. |
| Credentials in Jobs | Claude: long-lived token from `claude setup-token`, injected as `CLAUDE_CODE_OAUTH_TOKEN`. Codex: ChatGPT-login `auth.json`. Inject only for the Job's lifetime from Infisical; egress allowlist; no other secrets in the same Job. Verify in the spike whether concurrent Codex Jobs sharing one `auth.json` break token refresh; if so, serialise Codex sessions. |
| Quota as a first-class state | Subscriptions have rolling five-hour windows and weekly caps. The adapter classifies the "usage limit reached" response. The attempt becomes `quota_exhausted`, not `failed`. The node parks on a durable timer until the reset, or fails over to the other provider when its AgentProfile allows. Show remaining quota and parked runs in the UI. |
| Usage and cost | Read usage from the CLI JSON event streams (`claude -p --output-format stream-json`, `codex exec --json`). Record tokens per turn and per attempt. Show three figures labelled as such: tokens; **API-equivalent cost** from a versioned price catalogue; and **amortised subscription share**, meaning the monthly fee multiplied by the run's share of the month's tokens. Never present an estimate as a bill. |
| Budgets | Budgets are counted in tokens, turns and wall time in subscription mode. The orchestrator watches the event stream and terminates the Job when a limit is crossed. It also passes CLI limits such as `--max-turns` and a hard Job deadline. |
| `llm` nodes | In subscription mode, single-shot nodes (triage, classification, judging) also run through `claude -p` or `codex exec` with no tools and structured output. No direct HTTP calls to providers. |
| Extension: API keys | Same CLI adapters with `ANTHROPIC_API_KEY` or `OPENAI_API_KEY`. The usage ledger records the billed cost. Direct HTTP `llm` calls from Rust become allowed. |
| Extension: gateway | Only in API-key mode. Put an LLM gateway in front for per-run virtual keys, hard budgets at call time, provider routing and keeping provider keys out of sandboxes. Choose a proven gateway at that time. Schema impact is nil, because `cost_source` already distinguishes `subscription_estimate` from `api_billed`. |

### 4.4 Agent definitions as versioned configuration

Add an `AgentProfile` revisioned like workflows and pinned in each run:

`{role, harness: coding-agent|llm, system_prompt_ref@version, instructions, tools/MCP allowlist, model_policy {primary, fallbacks, escalate_on}, limits {tokens, usd, wall_time}, output_schema}`.

Harness adapters implement one interface: `start(packet) → event stream (message, tool_call, usage, artifact, heartbeat) → result(evidence packet)`. Initial adapters wrap the official CLIs: `claude -p --output-format stream-json` and `codex exec --json`, as required by subscription mode (§4.3). Further official clients or API-key adapters plug in without schema changes. Repository instructions use one canonical `AGENTS.md`, with `CLAUDE.md` importing it, so both clients read the same rules.

### 4.5 Project assistant and Olympus MCP server

- **API-first + MCP:** every command the UI can issue is also an MCP tool with the caller's permissions. Examples: create task draft, decompose, start run, answer clarification, query run/metrics, propose workflow edit. The owner can drive Olympus from the portal chat or from Claude Code/Codex on a laptop.
- **Project assistant (chat per project):** a planner agent with read access to repo, backlog, runs and metrics. It can *propose* actions: task drafts, epics with subtasks, workflow changes. Mutations appear as proposal cards the owner confirms. A project policy may allow auto-queueing for low-risk task types.
- **Discovery/spec workflow template:** idea → clarifying questions → spec → acceptance criteria → task decomposition → backlog. This productizes the SDD process the owner already uses. Its output is backlog items linked to the conversation.

### 4.6 Observability of agents and evals

- **Tracing:** one trace per run. Spans per node, attempt, LLM call and tool call, using the OpenTelemetry GenAI semantic conventions, exported to OpenObserve. Prompts and outputs are stored as redacted artifacts referenced from spans. The run view shows a live timeline of what the agent is doing.
- **Evals:** a golden task suite per role, seeded from calibration fixtures and grown from real tasks. It runs on every change to an agent profile, prompt or model, and nightly. Metrics: pass rate, first-pass acceptance, rework iterations, human interventions, cost and duration. Model routing defaults change only on eval evidence. This replaces the one-off calibration.
- **Product metrics:** cost per merged PR, lead time from task to merge and to production, rework rate, escaped defects (incidents linked to runs), and owner interventions per run.

### 4.7 Pull request as a first-class entity

Task → run → branch(es) → **PR** → review and CI checks → merge → candidate → deployment. Agents respond to PR review comments as a loop. Parallel runs on the same repo need a merge strategy: rebase step, conflict as a finding, optional merge queue. Store per-role branches/commits to satisfy ARCH-08 pairing. Human code review on GitHub is an optional `human` gate per workflow.

### 4.8 Credentials and sandbox for agent Jobs

- **GitHub App** (not PATs): the control plane mints short-lived installation tokens per Job, limited to one repository and the required permissions. Branch protection blocks direct pushes to protected branches.
- **Model access:** only the subscription credential (subscription mode) or a per-run gateway key (future API-key mode). **No** Infisical, cluster or cloud credentials in agent Jobs by default. Diagnostics run through Olympus-mediated, audited tools, not raw kube access.
- **Agent environment per project:** a container image or devcontainer definition with toolchain, dependency cache and service sidecars, so agents can actually run the project's tests. This is not addressed today and decides whether "QA agent runs tests" is real.
- **Egress allowlist:** model provider endpoints, GitHub, package registries. Ephemeral workspace volume. CPU/memory limits and wall-time limit per Job.

### 4.9 Human decisions and notifications

A single **decision inbox**: approvals, clarification requests, budget breaches, blocked runs and incident proposals, each with a deep link. A push channel such as a Telegram bot, e-mail or web push. Non-production decisions can be answered from the channel. Production approval stays in the authenticated portal session.

### 4.10 Governance

Global kill switch, per-project pause, maximum concurrent agent Jobs, daily and monthly token caps per ProviderAccount (orchestrator-enforced now, gateway-enforced in API-key mode), and per-run hard budgets. An audit log of every privileged action, including the assistant's proposals and who confirmed them.

### 4.11 Olympus operating itself

There is no card for Olympus's own image, Helios registration, namespace, migration runner, RBAC or backup (`foundation/inventory.md:12`: no workflow or image). Add a "self-hosting" slice. Olympus should be onboarded into Olympus as project #0 (dogfooding).

## 5. Contradictions and coherence debt (evidence)

These must be resolved by regeneration or patching before any card is dispatched.

**Production-only pilot (ARCH-09/10) vs staging-first documents**

- `prd.md:13`, `idea-brief.md:26,48,57` and `roadmap.md:22,25` still state staging as the first proof.
- `features/helios-delivery` is entirely staging (`spec.md:25`, `contracts/delivery-evidence.md:5`, all 8 cards).
- `features/staging-evidence` assumes a standing target. ARCH-10 explicitly creates none.
- `production-promotion`: `spec.md:27,41-43` and `sad.md:81` require staging evidence. The migration has `approval_events.staging_evidence_id NOT NULL` (`01_…up.sql:9,17`). `openapi.yaml:197-235` has `verificationKind=equivalent`, which is not in SQL.
- No table stores ARCH-10 disposable-fixture evidence.
- The following assume staging: project-provisioning (`spec.md:81-141`), OpenObserve AC-04 (`spec.md:27`), foundation examples (`foundation/README.md:14,16,31`), workflow-authoring AC-03 (`spec.md:26`) and its gate enum (`openapi.yaml:733`), task-workspace (`data-model.md:18`), `implementation-plan.md:12,67`, and `agent-tasks.md` R03/R04.

**Node/SQLite vs ARCH-01/03**

- All 11 staged migrations use the SQLite dialect: `json_valid`, `json_extract`, `GLOB`, `RAISE(ABORT)` triggers, `AUTOINCREMENT`, integer epochs.
- SADs still name Node and SQLite: durable-execution `sad.md:18,36,45-47,90`, plus staging-evidence, production-promotion, workspace-identity, incident-triage, onboarding, provisioning, environment-integrations, workflow-authoring and task-workspace.
- The durable-execution ADR is *Accepted* for SQLite (`adr/0001.md:10,26`). Task file hints are `lib/execution/*.js`, and tests use `node --test`.
- durable-execution excludes Kubernetes and multi-host scheduling (`spec.md:23-24`), contrary to ARCH-02.

**Direct Google vs Keycloak (ARCH-07)**

- workspace-identity OpenAPI uses `/api/auth/google/*`, the SAD draws a Google box, and the ADR title is "Bind verified Google subjects".
- `clarifications.md:11` says "Operator confirms Google client". The session cookie is still the prototype's `gf_session`.

**Parallel Dev/QA (ARCH-08)**

- Sequential RED → GREEN in `task-execution-contract.md:32` and `task-routing.md:8-9`.
- `durable-execution/spec.md:140` allows "one lease per scoped run". Steps have a linear `ordinal`.

**Same concept, different model**

- Step/node/stage naming across durable-execution, workflow-authoring and task-workspace.
- Attempt identity: durable-execution uses `(run_id, step_id, attempt_no)`; operations-metrics uses `attempt_id` plus ordinal with no step.
- Workflow revision is TEXT in durable-execution and INTEGER in workflow-authoring. Runs lack `workflow_id`. The pin is stored twice.
- `expectedTaskRevision` is in the API, but no column backs it.
- Three idempotency schemes. The durable-execution one stores no fingerprint, yet claims to detect reuse with different inputs.
- Four event tables with different keys. Event names are mixed: `onboarding.registration.confirmed.v1` vs `staging.verdict.recorded` vs `environment.binding-revised`.
- Tenancy: some tables key on `(workspace_id, …)`, staging/promotion use global IDs, and task-workspace uses `(project_id, task_id)`.
- `target_revision` is opaque TEXT in staging/promotion and INTEGER in environment-integrations.
- Findings are modelled three ways (`production_findings`, none in staging, incident fingerprint). durable-execution T7 "persist findings" has no table.
- Usage is stored twice: `attempts.usage_json` and the `ops_usage_event` ledger.
- Environment bindings are stored both as onboarding `bindings_json` and as normalized environment-integrations tables.
- API prefixes are mixed: `/api/…` and `/projects/…`.

**Status and budget modelling**

- Run, step and attempt statuses are free TEXT with no transition table.
- There is no max-attempts setting, no run, task or project budget (only per-role), and no enforcement during an attempt.
- `operation_key` is unique per attempt, so an attempt can perform only one external operation.

**Unwired integrations**

- No GitHub auth model anywhere.
- No webhook/CI evidence intake path through Cloudflare Access.
- No OpenObserve alert → `/api/operations/signals` path.
- No guarantee that Constant Learning emits an image-digest label, so incident correlation is unverifiable.
- `production_observations` does not link to `operational_incidents`.

## 6. Canonical core model (to write before any SQL)

One shared vocabulary in [CONTEXT.md](../CONTEXT.md) and one core schema. Feature dossiers extend it; they never redefine it.

| Entity | Notes |
|---|---|
| Project, Repository, Environment, Target binding | Single-tenant install. `project_id` is the scope key. Drop `workspace_id` unless multi-tenant hosting becomes a goal. |
| Task, TaskRevision | Business state: draft → backlog → in_progress → in_review → done / cancelled. Separate from run state. |
| WorkflowDefinition, WorkflowRevision | Immutable published graph (§4.1). |
| AgentProfile, AgentProfileRevision, PromptRevision | §4.4. |
| Run | Pins task revision, workflow revision, agent profile revisions, model catalogue revision, base SHA and budget. |
| NodeExecution (the one name for step/node/stage), Attempt | Explicit status enums with an allowed-transition table. |
| AgentSession, ModelTurn, ToolCall | From the CLI JSON event stream (and the gateway in API-key mode). `ModelTurn` carries tokens and `cost_source`. |
| Operation | External side effect with stable key, expected state, observed result and reconciliation status. Many per attempt. |
| Artifact | Object-store key, digest, size, media type; produced by an attempt, optional `derived_from`. |
| Finding | One table: source (review, QA, CI, staging, production, incident), severity, evidence, routed-to role, resolution. |
| PullRequest, Branch, Commit | Per-role branches for ARCH-08. |
| Candidate, VerificationEvidence (kinds: ci, disposable_fixture, staging_window, production_window), Approval, Deployment, Rollback | Approval references `verification_evidence_id` of any kind, not staging only. |
| Signal, Incident | Linked to deployment and candidate when the digest is known. |
| DecisionRequest | The inbox item for any `human` node, approval or escalation. |
| ProviderAccount, QuotaWindow, UsageLedger, PriceCatalogueRevision, Budget | Budgets at run, task, project and global scope. Quota windows per subscription account. |

Conventions:

- PostgreSQL dialect; `timestamptz`; UUIDv7 IDs.
- One idempotency table: `key`, `request_fingerprint`, `response_ref`.
- One outbox/event table. Event names `domain.entity.verb.v1`.
- API under `/api/v1`; OpenAPI generated from one source.

## 7. Proposed decisions

These are proposals for owner acceptance. On acceptance, move them into [architecture-decisions.md](architecture-decisions.md).

| ID | Proposal |
|---|---|
| ARCH-16 | Agent harness interface with `coding-agent` and `llm` kinds. Runtime/provider is catalogue data, not an enum. Claude Code (`claude -p`) and Codex (`codex exec`) CLI adapters first. |
| ARCH-17 | **Revised 2026-12-13:** ProviderAccount abstraction with `billing_mode: subscription \| api_key`. Subscription-first through the official CLIs only. Quota exhaustion is a parked state with failover. Usage is labelled tokens, API-equivalent estimate and amortised share. API keys and a gateway are extensions (§4.3). |
| ARCH-18 | **Revised 2026-12-13:** own orchestrator per ARCH-03 with a written kernel spec. Closed primitive set from established patterns; proven crates only (Tokio, Axum, sqlx, kube-rs); fault-injection tests per primitive. Restate considered and rejected (§4.2). |
| ARCH-19 | Typed node taxonomy with bounded back-edges, conditions, `human`, `wait`, `map`/`join`, `subflow`, per-node timeout/retry (§4.1). Amends ARCH-14. |
| ARCH-20 | Versioned AgentProfile and prompt revisions, pinned in runs. Canonical `AGENTS.md` per repository. |
| ARCH-21 | API-first with an Olympus MCP server. Project assistant proposes, owner or policy confirms. Discovery/spec workflow template produces backlog items. |
| ARCH-22 | OpenTelemetry GenAI tracing per run into OpenObserve. Continuous eval suite gates model, prompt and routing changes. |
| ARCH-23 | PullRequest as a first-class entity. GitHub App with short-lived per-Job installation tokens. No provider, cluster or Infisical credentials in agent Jobs by default. |
| ARCH-24 | Artifacts in object storage (Azure Blob directly, or an S3-compatible in-cluster store) behind one interface. Supersedes the PVC part of ARCH-05. |
| ARCH-25 | Decision inbox plus a push notification channel. Production approval only in an authenticated portal session. |
| ARCH-26 | **Resolved 2026-12-13: Rust kept (ARCH-01).** Harness adapters wrap the Claude Code and Codex CLI JSON event streams inside the Job. |
| ARCH-27 | **Rejected 2026-12-13: keep the ARCH-12 order.** §8 remains as the considered alternative. |

## 8. Considered milestone order (rejected 2026-12-13)

The owner kept the ARCH-12 order. This section stays as the record of the alternative and of the capabilities the ARCH-12 slice still has to include.

The Phase 0 infrastructure lane (F05/F06, OpenObserve) continues in parallel. It is a prerequisite for M3, not for M0–M2.

| Milestone | Outcome | Proves |
|---|---|---|
| M0 Walking skeleton | Core service + PostgreSQL + orchestrator kernel + one CLI harness adapter running locally. A fixed workflow (plan → implement ∥ QA → review loop → PR) on a sandbox repo. Live run view with per-call timeline and cost. | The orchestrator kernel, the harness interface and usage metering work. |
| M1 Agent loop on real repositories | GitHub App, Kubernetes Job harness with project agent environment, second adapter, published workflow revisions, decision inbox and notifications, budgets and kill switch. Olympus itself is project #0, Constant Learning project #1. | Agents reliably reach a mergeable PR. Cost per PR is known. |
| M2 Assistant and intake | Olympus MCP, project assistant chat, discovery/spec workflow producing backlog items, visual workflow editor with loops and human nodes. | "Tell it what to change and watch it go through the backlog." |
| M3 Delivery | CI candidate, ARCH-10 disposable verification, exact-candidate approval, Constant Learning production promotion, post-deploy observation, rollback proposal. | Safe production delivery from an agent-produced PR. |
| M4 Operations loop | OpenObserve alert → signal → incident → linked backlog task, digest correlation. | Closed loop from production back to the backlog. |
| M5 Quality and cost optimisation | Eval suites, data-driven model routing, portfolio dashboards. | Cheaper models where evidence allows. |
| M6 Portfolio | Starter provisioning, full environment administration, more projects. | Product breadth. |

**Handling the existing dossiers:** keep the 13 dossiers as reference. Delivery-safety content (approval binding, fencing, reconciliation, evidence provenance) carries over almost unchanged into M3/M4. Do not patch 11 SQLite migrations and 97 cards one by one. Write the core model (§6) and an M0/M1 spec. Then regenerate only the tasks for the next milestone. Mark the rest `deferred`.

## 9. Open questions for the owner

1. ~~Control-plane language~~ — resolved: Rust.
2. ~~Durable execution~~ — resolved: own orchestrator with a kernel spec (ARCH-18 revised).
3. ~~Milestone reorder~~ — rejected: ARCH-12 order kept.
4. ~~Model billing~~ — resolved: subscriptions first, API keys and gateway as extensions (ARCH-17 revised).
5. Where do agent Jobs run until capacity is measured: the single Helios node with quotas, a separate node, or the owner's machine as a local runner?
6. Notification channel for the decision inbox: Telegram, e-mail or web push?
7. Single-tenant install (drop `workspace_id`)?

## 10. Gap check against the regenerated packages

A parallel planning pass created [rust-core](features/rust-core/spec.md) and [agent-delivery](features/agent-delivery/spec.md) and superseded earlier manifests now available in Git history. rust-core AC-04–06 already cover fenced claims, atomic result commit with joins, timers, manual waits and cancellation. As of 2026-12-13, they do not yet cover:

- **Subscription mode (§4.3):**
  - ProviderAccount with `billing_mode`
  - CLI credential injection (`CLAUDE_CODE_OAUTH_TOKEN`, Codex `auth.json`)
  - `quota_exhausted` as a parked state with durable-timer resume and provider failover
  - concurrency per subscription account
  - usage labelled as tokens, API-equivalent estimate and amortised share
- **External signal inbox (§4.2):** correlation of CI webhooks and other producer callbacks to a waiting node, including the signal-before-wait race. Also the ingress path through Cloudflare Access.
- **Kubernetes Job liveness:** a watch/reconcile loop that separates a dead Job from a slow one.
- **Versioning:** an interpreter-version field so an orchestrator upgrade cannot change the semantics of in-flight runs.
- **AgentProfile and prompt revisions pinned per run (§4.4), and per-turn trace of the CLI event stream (§4.6).**
- **Missing slices:**
  - decision inbox with push notification (§4.9)
  - Olympus MCP and project assistant (§4.5)
  - GitHub App credential model (§4.8)

Add these to the packages' acceptance criteria, or record them as explicit deferrals, before their cards are dispatched.
