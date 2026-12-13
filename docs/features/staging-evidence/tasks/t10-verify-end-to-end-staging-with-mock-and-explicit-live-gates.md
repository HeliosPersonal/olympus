---
id: "T10"
title: "Verify end-to-end staging with mock and explicit live gates"
layer: "tests"
deps: ["T8", "T9"]
blocks: []
acs: ["AC-10"]
files_hint: ["tests/staging-pilot.spec.js", "tests/fixtures/staging/", "package.json"]
owner: "Olympus implementer"
estimate: "S"
context_budget: "M"
status: "todo"
step: ""
---

# T10 — Verify end-to-end staging with mock and explicit live gates

## Place in the sequence

- **Blocked by** T8 — Expose the staging evidence projection, T9 — Render delivery evidence and findings in the task inspector
- **Blocks** —
- **Wave** 8
- **Delivery role** tests · model tier **balanced** for authoring the fixture · **fast** for repeated read-only fixture checks · local or fixture mode until explicitly authorized

## Why (user story)

> **As a** QA operator
> **I want** to review assertions from an isolated testing identity
> **So that** I can trust that evidence belongs to the pinned rollout

— `spec.md §4, US-03, verbatim` · [source](../spec.md)

This task delivers end-to-end mock outcomes and a scoped real-host checklist.

## Inlined context

> Pin candidate, requested desiredCommit, dispatch key and target revision. Authenticate the expected workflow; compare envelope project, environment, namespace, sourceSha, imageDigest, desiredCommit, workflowRunId, producerWorkflowRunId and targetRevision to the verified operation. Keep its redacted projection separate. Run the pinned project smoke profile against the verified digest and target generation. Compare authoritative generation at window start, during sampling and before committing the verdict; missing proof or takeover denies ready and appends a finding.

— `sad.md §6, runtime view, verbatim` · [source](../sad.md)

> Stage approval consumes an immutable candidate joined to CI workflow run, observed digest, target revision, smoke and observation evidence. Failed, missing or superseded evidence cannot become staging-ready.

— `ADR 0001 §Decision outcome, pilot baseline, verbatim` · [source](../adr/0001.md)

> Grant staging only to the least-privileged delivery and observer accounts. Store redacted evidence and references to controlled CI and OpenTelemetry sources, excluding bot tokens, database credentials and real learner identifiers. An agent never writes to the cluster directly.

— `spec.md §6.1, authorization and data limits, verbatim` · [source](../spec.md)



If the code disagrees with a referenced assumption, capture the discrepancy and revise the agreed plan. Do not silently widen scope.

## Data delta

No DB changes. Use reads and writes from the execution service as scoped to this task.

## API contract

No new public endpoint. Reuse the versioned task and evidence types.

## Acceptance criteria

### AC-10 — cross-context

> **Given** a local fixture and a separately enabled live staging integration
> **When** the gate runs
> **Then** fake end-to-end cases always execute and a live pass requires verified staging bindings; missing live access is reported explicitly.

— `spec.md §5, AC-10, verbatim` · [source](../spec.md)

## Checklist

- Run the cross-feature autonomy acceptance in [test-plan.md](../test-plan.md#cross-feature-autonomy-acceptance). Verify that only Start occurs before staging readiness, including on an in-budget rework fixture. Use a simulated consumer for the promotion handoff. [Production promotion T7 and T8](../../production-promotion/tasks/tracker.md) own real approval and post-release verification.

- Keep writes within the listed modules, in a task worktree when using both clients.
- Add a failing acceptance check based on the quoted scenario, implement the smallest change and rerun it.
- Run the applicable build and tests. Mark any real GitHub, Kubernetes, identity or CLI check skipped when not configured.

## Edge cases

| Case | Expected behavior |
|---|---|
| Inputs stale, invalid or outside project scope | Return a blocked or hidden result with no external change |
| Existing operation or evidence discovered during retry | Reuse the correlation key and verify the winning result |
| Live prerequisites missing | Reproduce using the synthetic fixture and report the live readiness blocker |

## Definition of Done

Pass the planned test for AC-10 in `tests/staging-pilot.spec.js` and record verification output. Live credentials, production promotion or broad repository/cluster writes require an explicit grant.
