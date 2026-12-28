---
status: Draft
authority: ARCH-01–42
---

# Specification — Independent agent execution and candidate verification

## 1. Context

Run role-separated developer and QA work behind a common scoped task contract, then connect exact, independently verified evidence to the release pipeline.

## 2. Scope

Execute this package through the [active queue](../../implementation-plan.md). The [owner decisions](../../architecture-decisions.md) define the baseline. Earlier dossiers are reference material.

## 3. Boundaries

Live work needs scoped authorization. Retain secret-free evidence. Keep deployment and rollback approval candidate-specific. The default budget of a run is 4 hours of wall time and 5 attempts per step; owner-channel stores it as its `budget_policy` and this package adopts it as stated (ARCH-34).

Subscription mode uses the owner's own Claude and Codex accounts through their official CLIs only. Never extract their OAuth tokens for direct API calls or proxies, and never share one account between people. The Codex adapter is deferred beyond release 1 (ARCH-42). API-key accounts and a model gateway are later extensions ([ARCH-17](../../architecture-decisions.md#confirmations-from-2026-12-13)). Agent profiles, traces, the GitHub App and agent Job placement follow ARCH-20, ARCH-22, ARCH-23 and ARCH-29 in the [decision record](../../architecture-decisions.md#accepted-on-2026-12-13).

## 4. User stories

### US-01

As the Olympus owner, I want to run role-separated developer and QA work behind a common scoped task contract, then connect exact, independently verified evidence to the release pipeline so that I can verify the next phase against concrete evidence.

## 5. Acceptance criteria

### AC-01 — Prepare a context pack and an immutable analyst brief

An explorer step on the fast tier reads the repository at the pinned source revision without writing and produces a context pack: relevant files with line ranges, existing conventions, test commands, related decisions, prior findings and similar tasks. Every path and line range is verified to exist at that revision. The analyst then writes the brief from the task text and the context pack. Persist an analyst artifact with acceptance criteria, cases, declared interfaces and a distinct revision. Reject unclear or incomplete evidence. Every Developer and QA attempt pins the same accepted revision. A requirement change requires a new recorded revision and invalidates any paired test verdict based on superseded criteria. Developer and QA receive the same context pack revision, and rework reuses it unless the source revision changes.

### AC-02 — Pin separate worktrees and role-owned revisions

Create separate local fixture worktrees for Developer and QA from pinned references without using a user checkout. QA can read declared interfaces and create acceptance checks in its own scope. Developer cannot amend QA checks. A fallback or conflict does not silently change a pinned source or branch owner.

### AC-03 — Validate one scoped task packet and result contract for the agent runtime

The Claude Code adapter consumes one versioned task envelope with role, immutable revision, permitted tools, budget and deadline. Validate normalized outputs, stable artifact references, findings and explicit missing usage. Invalid evidence and unsupported client features yield a visible configuration or execution failure. The adapter invokes only the official Claude Code CLI in non-interactive mode and parses its event stream. The runtime interface leaves room for a Codex adapter, which is deferred beyond release 1 (ARCH-42). The adapter classifies expired authentication and exhausted subscription quota as distinct outcomes, and records the client version, resolved model and a digest of the instructions supplied to each attempt. Each attempt pins its role profile revision and the blob SHA of the repository's `AGENTS.md` at the pinned commit (ARCH-20). The same runtime interface runs tool-less `llm` steps that return schema-validated JSON (ARCH-16). Each parsed agent turn becomes a span with OpenTelemetry GenAI attributes, and the full transcript is stored as an artifact (ARCH-22). No third-party runtime, arbitrary shell or unapproved metering gateway is needed. Adapters run in an agent image built by Olympus CI with pinned CLI versions and automatic updates disabled, and a CLI or image change reruns the calibration fixtures before use. Fill the capability catalogue from CLI probes. Redact at write time: transcripts, spans, pull request bodies and outbox messages pass through a registry of known secret values and pattern detectors before storage.

### AC-04 — Render an isolated Kubernetes agent Job from a scoped grant

A role attempt yields a Job in an allowed execution namespace with an isolated workspace, scoped identity, wall-time and resource limits, approved egress and no broad platform credentials. A missing grant or cross-project request must be denied before a Job is created. Store an operation key and reconcile an existing Job before any retried submission. The Job receives only the credential of the provider account assigned to the attempt, mounted from a secret reference and absent from logs, prompts and artifacts. The orchestrator watches each Job and its pod: eviction, out-of-memory termination, image pull failure, deadline expiry and a missing pod become classified attempt outcomes, and a Job that outlives its lease is deleted before the step is retried. Live Jobs run in namespace `olympus-agents` on the existing K3s node with no node selector, taint or toleration (amended 2026-12-28), within the namespace quota, with egress only through the allowlisting proxy and no route to PostgreSQL or the Kubernetes API (ARCH-29). The Job spec passes Pod Security `restricted`, disables service-account token mounting, limits ephemeral storage, and blocks cluster pod and service ranges and node metadata. The kubelet of the K3s node limits the processes of each pod. The Job reaches Olympus only through one artifact and tool route with an attempt-scoped token bound to its fencing value. The egress allowlist is versioned per role. One Job at a time uses a subscription account. Its credential is a long-lived token that no Job refreshes, so nothing writes to the secret reference. Expired authentication parks the step and alerts the owner. Finished Jobs expire through a TTL, and a reaper removes orphaned Jobs and worktrees. The namespace, quota, network policies, proxy and admission policy come only from the Helios manifests of constant-learning-poc/T11, and the rendered Job is tested against them (ARCH-42).

### AC-05 — Authorize named Git, PR and CI tools per role and project

Typed operations validate caller, agent worktree, project, run, role, repository, environment, operation and immutable version. A human browser session or unscoped agent request cannot authenticate a machine command. Reject expired, revoked or cross-project grants and log a redacted audit event. A successful tool acknowledgment never counts as deployment or independent QA proof. Agents hold no GitHub credential and no route to these operations, which the orchestrator runs for a claimed step. Olympus pushes, opens pull requests and starts CI through its GitHub App, with an installation token narrowed to one repository and the operation's permissions, and writes only to `olympus/*` branches, apart from the verified pull request merge of AC-12 (ARCH-42). Record each pull request with its number, head SHA, base and check, review and merge state, updated from HMAC-verified webhooks and scheduled reconciliation (ARCH-23). The GitHub App has no workflow permission. Changes to protected paths, namely CI workflows, Dockerfiles, deployment files, `AGENTS.md`, `CLAUDE.md`, `.claude/`, `.mcp.json` and the paths that each project adds, are flagged for owner review. Only the token-minting component holds the App private key, and a drill rotates the key and the webhook secret.

### AC-06 — Reconcile scoped branch, PR and CI operations after a lost response

Reserve a stable key and expected resource revision before each permitted external write. A timeout after provider acceptance resolves to the same branch, PR or CI execution after restart. A changed payload, wrong target or unverifiable response becomes a blocked finding. Do not retry an uncertain external mutation without reading authoritative state.

### AC-07 — Verify the exact Developer and QA commit pair

Compose the two exact immutable commits in a temporary verification ref and preserve the original role ownership of acceptance checks. The verdict binds task, run, analyst criteria revision, Developer SHA, QA SHA and verified composed tree. Changes to either SHA, criteria or composed tree invalidate the verdict. Missing contributions and merge conflicts are visible findings.

### AC-08 — Return failed verification to the responsible role with retained evidence

Track implementation, QA, environment or requirement failures using the same scoped task and stable attempt history. Route test corrections only to QA with recorded review; route implementation defects only to Developer. Resume from the last verified checkpoint within the pinned budget. An ambiguous classification or exhausted limit remains blocked; out-of-scope work is linked and not silently folded into the run. The `ci` step waits durably for the check conclusion, with a timeout, before its gate decides. A failed CI check is a finding routed to Developer and bounded by the rework edge limit. An Oracle review step, an `agent` node with a reviewer profile, checks the paired verdict and evidence before CI and release gates, and its findings use the same routing.

### AC-09 — Account for provider accounts, quotas, usage and budget outcomes

Register each provider account with its billing mode and concurrency limit. Subscription accounts come first and API-key accounts are a later extension. Dispatch never exceeds an account's limit. A quota-exhausted attempt parks its step on a durable timer until the reported reset without consuming its attempt ceiling, and moves to another account or runtime only when the role policy allows it. Record scoped model and attempt, provider usage when available, explicit estimates or unknowns, elapsed time and exhaustion reasons. Label usage as provider-reported tokens, an API-equivalent estimate or an allocated subscription share; subscription runs never report billed spend. The allocated share spreads the monthly subscription fee over a 30-day window by time: an attempt's share is the fee times its elapsed time divided by 30 days (owner-confirmed, ARCH-34). An attempt with no provider account is recorded with billing mode `api_key` (owner-confirmed, ARCH-34). Budgets limit tokens, attempts and wall time, and money limits apply only to API-key accounts. Duplicate events do not increase cost. Use portable CLI evidence without assuming an unapproved gateway or billing path. Keep the pricing revision used for every estimate. Roll usage up to each pull request and task so cost per pull request is available with the same labels. The portal shows cost per task and per pull request with these labels.

### AC-10 — Exercise a browser-closed task through independent agent verification

Start a synthetic task from the existing UI, close the browser, and prove that the two role-owned branches, a pinned evidence pair and artifact references are retained across restart. Force rework once and verify it is visible under the same run without rerunning a completed independent branch unnecessarily. No production mutation is authorized by this fixture.

### AC-11 — Dispatch the approved release workflow through the GitHub App

Olympus dispatches the guarded deploy workflow of the approved target through the GitHub App, with an installation token narrowed to the deploy repository and the `actions` permission of the operation, and no other credential. The request carries exactly the four workflow inputs of one recorded approval and is refused when it differs from that approval. The run is found again by the run name that contains the approval ID. A lost response never causes a second dispatch: Olympus reads the workflow runs before it writes, and it maps a refusal and an unknown outcome to different errors. The orchestrator binary composes the dispatcher into its deploy step and refuses to start in release mode without the App configuration. The same dispatcher serves approved `deploy` and `rollback` operations. Tests use a fake GitHub HTTP server only; no live write.

### AC-12 — Merge the verified pull request and prepare the release candidate

Developer and QA work reaches `main` of the target project through one integration pull request whose head is the composed commit. Olympus merges it when that exact head has a passing paired verdict and successful required checks, `main` still equals the verified base, no blocking finding was raised against the current verdict and no protected path changed. Findings of superseded verdicts do not block. The merge request pins the head SHA. A moved head or base returns to composition and verification before anything is merged. A protected-path change, or a project with automatic merge disabled, waits for the owner's own merge, and Olympus resumes after either kind of merge. After it, Olympus confirms that the merged tree equals the verified tree, dispatches the candidate build once for that commit on `main` and records the pair evidence. A different tree blocks the run with a finding and produces no candidate. A lost response is reconciled by reading the pull request and the workflow runs before any new write. Automatic merge is a project setting and is off by default. A merge never approves a release (ARCH-42).

### AC-13 — Build project toolchain images and run paired checks in a Job

A project names the agent image that contains its toolchain. The Constant Learning image contains the pinned .NET SDK, `git` and the pinned Claude Code CLI. The image is published by digest. Developer and QA can build the project and run the tests that need no Docker inside their Job. Paired verification runs the pinned check commands on the composed tree in a separate Job without a provider credential, and its result binds the tree, the commands and the image digest. Tests that need Docker, such as the PostgreSQL tests of Constant Learning, run in GitHub Actions on the same composed commit and are required checks. A test skipped in the Job is counted and named, never reported as passed. The Job obeys the isolation of AC-04. A missing toolchain, a timeout and a failed check are distinct outcomes.

### AC-14 — Compose the live delivery runtime

The orchestrator binary composes the delivery executor, the agent step handler, the operation handler, the Job runner, the repository mirror and the release dispatcher from configuration. The API serves the built portal. Each binary refuses to start in live mode when a required setting is missing and names the setting without printing its value. One machine-readable list of the variables, Secret keys and database roles each binary reads is published for constant-learning-poc/T11. Commands publish the role profiles, the egress allowlist and the agent workflow, register a provider account and a repository, and switch automatic merge for a project.

## 6. Verification

Use the [test plan](test-plan.md) and [tracker](tasks/tracker.md).
