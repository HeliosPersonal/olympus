# Epic — durable-execution

**Spec** [spec.md](../spec.md) · **Design** [sad.md](../sad.md) · **Data model** [data-model.md](../data-model.md) · **API** [Version 1 interface](../contracts/interface.md) · **ADR** [0001](../adr/0001.md)

## Goal

Start an authorized run from a backlog task and see its durable progress after closing the browser.

## Scope

- **In** Use one versioned task and result contract for Codex and Claude Code and expose usage, feedback and checkpoints.
- **Out** Production promotion, live Kubernetes or secret operations, and repository provisioning are separate features.

## Task map

```mermaid
flowchart LR
    T1["T1 Persist immutable run identity"]
    T2["T2 Fence claims and recover expired attempts"]
    T3["T3 Normalize the first runner contract with a fake adapter"]
    T4["T4 Add a bounded Codex CLI adapter"]
    T5["T5 Add a bounded Claude Code CLI adapter"]
    T6["T6 Run the server scheduler and reconcile side effects"]
    T7["T7 Persist findings, budgets and safe rework decisions"]
    T8["T8 Expose authenticated start and event projections"]
    T9["T9 Render the durable run and decision state"]
    T10["T10 Gate the pilot with shared fixture and restart tests"]
    T1 --> T2
    T3 --> T4
    T3 --> T5
    T2 --> T6
    T3 --> T6
    T2 --> T7
    T3 --> T7
    T1 --> T8
    T6 --> T8
    T7 --> T8
    T8 --> T9
    T4 --> T10
    T5 --> T10
    T6 --> T10
    T7 --> T10
    T9 --> T10
```

## Tasks

See [tracker](tracker.md) and [tasks.json](../tasks.json).

| # | Task | Layer | Blocked by | DoD |
| --- | --- | --- | --- | --- |
| T1 | [Persist immutable run identity](t1-persist-immutable-run-identity.md) | migration | — | Pass the planned test for AC-01 in tests/execution-store.test.js and record verification output. |
| T2 | [Fence claims and recover expired attempts](t2-fence-claims-and-recover-expired-attempts.md) | infra | T1 | Pass the planned test for AC-02 in tests/execution-leases.test.js and record verification output. |
| T3 | [Normalize the first runner contract with a fake adapter](t3-normalize-the-first-runner-contract-with-a-fake-adapter.md) | ports | — | Pass the planned test for AC-03 in tests/execution-contract.test.js and record verification output. |
| T4 | [Add a bounded Codex CLI adapter](t4-add-a-bounded-codex-cli-adapter.md) | infra | T3 | Pass the planned test for AC-04 in tests/codex-adapter.test.js and record verification output. |
| T5 | [Add a bounded Claude Code CLI adapter](t5-add-a-bounded-claude-code-cli-adapter.md) | infra | T3 | Pass the planned test for AC-05 in tests/claude-adapter.test.js and record verification output. |
| T6 | [Run the server scheduler and reconcile side effects](t6-run-the-server-scheduler-and-reconcile-side-effects.md) | app | T2, T3 | Pass the planned test for AC-06 in tests/execution-recovery.test.js and record verification output. |
| T7 | [Persist findings, budgets and safe rework decisions](t7-persist-findings-budgets-and-safe-rework-decisions.md) | domain | T2, T3 | Pass the planned test for AC-07 in tests/execution-policy.test.js and record verification output. |
| T8 | [Expose authenticated start and event projections](t8-expose-authenticated-start-and-event-projections.md) | ports | T1, T6, T7 | Pass the planned test for AC-08 in tests/execution-api.test.js and record verification output. |
| T9 | [Render the durable run and decision state](t9-render-the-durable-run-and-decision-state.md) | ui | T8 | Pass the planned test for AC-09 in tests/durable-run.spec.js and record verification output. |
| T10 | [Gate the pilot with shared fixture and restart tests](t10-gate-the-pilot-with-shared-fixture-and-restart-tests.md) | tests | T4, T5, T6, T7, T9 | Pass the planned test for AC-10 in tests/execution-pilot.spec.js and record verification output. |

## Risks / Hard rules

Reuse Olympus authenticated roles. Derive authority from workspace and project, verify ownership on every API read and write, and use server-issued action grants for PR changes. Untrusted repository content and runner output remain data. No secrets in prompts, reports, state snapshots, argv or logs. Workspace permissions grant no cluster access.
