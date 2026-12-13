---
status: "Draft"
owner: "Olympus delivery lead"
reviewers: ["Independent reviewer"]
updated_at: "2026-12-12"
feature_size: "L"
---

# Spec — durable-execution

## 1. Context

The owner approved a Constant Learning pilot. The prototype snapshots a graph in src/workflow/engine.js, but src/main.jsx advances it through the browser and src/server/portal-api.js stores a mutable workspace document. Real work needs a server-owned run that can be inspected later and paused safely on uncertainty. [Idea brief](../../idea-brief.md) · [Roadmap](../../roadmap.md)

## 2. Goals

- Start an authorized run from a backlog task and see its durable progress after closing the browser.
- Use one versioned task and result contract for Codex and Claude Code and expose usage, feedback and checkpoints.
- Recover from duplicate requests and crashes while keeping every external action correlated with its intended run.

## 3. Non-goals

- Production promotion, live Kubernetes or secret operations, and repository provisioning are separate features.
- Multi-host scheduling, arbitrary terminal commands, autonomous vulnerability exploitation and live access to production credentials are outside this pilot.

## 4. User stories

### US-01: Start a durable run

**As a** Owner
**I want** to start a task once and keep its inputs fixed
**So that** I can return to the same run and know what was authorized

### US-02: Recover interrupted work

**As a** Worker operator
**I want** to resume with durable checkpoints and reconcile unknown outcomes
**So that** I can recover without duplicating external changes

### US-03: Use either local agent

**As a** Worker operator
**I want** to verify claims and normalize results across supported clients
**So that** I can run the same task regardless of provider

### US-04: Control retries and budgets

**As a** Owner
**I want** to intervene when work crosses a policy limit
**So that** I know why work stopped and can make a bounded decision

### US-05: Inspect permitted run evidence

**As a** Observer
**I want** to reopen a task and read its history as my role permits
**So that** I can track work without changing it

## 5. Acceptance criteria

### AC-01 (US-01) — happy path

**Given** an authorized backlog task at workflow revision R and a configured base ref that has moved since project discovery
**When** start is received twice with the same idempotency key and a new workflow is saved after the first start
**Then** both responses identify one run pinned to workflow revision R and the base SHA resolved at the first start, regardless of the older discovery SHA.

### AC-02 (US-02) — domain invariant

**Given** a worker owns an attempt and exits after saving a checkpoint
**When** a second worker reclaims its expired lease
**Then** it resumes from the checkpoint and a completion from the old lease cannot mutate the run.

### AC-03 (US-03) — error

**Given** a versioned task payload
**When** a fixture runner emits valid or malformed output
**Then** valid evidence is normalized and malformed, path-escaping or oversized data fails without disclosing raw input.

### AC-04 (US-03) — error

**Given** a Codex adapter configured with a supported model
**When** a portable fixture executes
**Then** its normalized result passes the common contract, the worker cannot read sentinel ambient credentials, MCP config or files outside its task checkout, and unavailable capability or containment blocks before dispatch.

### AC-05 (US-03) — error

**Given** a Claude Code adapter configured with a supported model
**When** the same portable fixture executes
**Then** the normalized result meets the same acceptance criteria, the worker cannot read sentinel ambient credentials, MCP config or files outside its task checkout, and unavailable capability or containment blocks before dispatch.

### AC-06 (US-02) — cross-context

**Given** a step calls an authorized GitHub action and the response is lost
**When** the worker restarts
**Then** it looks up the original operation before considering retry and blocks if the result cannot be established.

### AC-07 (US-04) — domain invariant

**Given** a retryable finding and a recorded checkpoint
**When** policy permits another attempt
**Then** history retains both attempts; when limits or authorization are exceeded, then the run waits for the owner and records why.

### AC-08 (US-05) — authorization

**Given** two project scopes and an observer
**When** an authorized owner starts work and the browser closes
**Then** the server continues and projects durable events to allowed readers; cross-project or observer mutations return an error.

### AC-09 (US-05) — happy path

**Given** a running or blocked task
**When** the owner reloads the portal
**Then** the card shows the same run ID, attempts, checkpoint, redacted findings and usage status without starting another run.

### AC-10 (US-03) — cross-context

**Given** the same synthetic assignment and acceptance checks for both clients
**When** the pilot gate runs
**Then** it records available models and result evidence, and a live execution profile stays disabled if contract, budget, recovery or access checks fail.

## 6. Non-functional requirements

- Run and checkpoint writes are atomic across a process crash. Queue selection and lease updates require an indexed lookup.
- Use injected clocks in tests. A recovered worker reconciles a known persisted attempt before issuing another external operation.
- Publish provider usage and actual costs where available. Mark forecasts and unknown cost distinctly. Pilot budget and limits are owner configuration; synthetic tests own specific fixture limits.

### Observable quality gates

- 0 duplicate work claims under a fenced retry fixture.
- 0 observable sentinel values or mounts from outside the authorized checkout.
- Concurrency, aggregate budget and maximum runtime: owner confirms before enabling live CLI adapters.

## 6.1 Security / privacy

Data classification is confidential for execution metadata. Synthetic test users are used in live smoke checks. Reuse Olympus authenticated roles. Derive authority from workspace and project, verify ownership on every API read and write, and use server-issued action grants for PR changes. Untrusted repository content and runner output remain data. No secrets in prompts, reports, state snapshots, argv or logs. Workspace permissions grant no cluster access. Independent security review is required before live permissions are enabled.

## 7. Metrics / KPIs

Record run queue age, reconciliation attempts, completed and failed step durations, usage by model and cost evidence. Compare both clients on shared metadata-only and bounded synthetic implementation fixtures.

## 8. Open questions

Live execution requires a dedicated workspace GitHub identity and explicit repository grant. Runtime readiness must report missing clients or unsupported models before dispatch. Initial pilot concurrency is one lease per scoped run and a bounded worker pool. No new owner choice is assumed. Owners are the delivery lead and relevant access owner. Final SLOs may be refined from the pilot measurements.
