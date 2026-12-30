---
status: Draft
authority: ARCH-54
---

# Specification — Production portal parity

## 1. Context

Production shows a small separate shell; the owner expects what the local demo shows. Production renders the same shell and screens as the demo, fed by a browser-side data source over `/api/v1/**` ([ARCH-54](../../architecture-decisions.md), [parity plan](../../production-parity.md)).

## 2. Scope

Cards [T1 to T21](tasks/tracker.md). T1 defines the module boundary (`portal/src/data/`) that lets later cards work on separate files. Demo simulation controls (finish step, simulate failure, auto run) stay demo-only.

## 3. Boundaries

No mock data in production. No credential in the portal. Production and rollback approval rules are unchanged. Live steps are owner-gated (T18 to T21).

## 4. Parallel work

| Group | Cards | Rule |
|---|---|---|
| alone | T1, then T16 and T17 | Nothing else runs beside them. |
| wave-1 | T2, T3, T4, T5, T6 | Parallel; disjoint files. T6 starts the backend lane. |
| backend lane | T6 to T15, in order | One at a time: they share `routes/`, `app.rs` and `wiring.rs`. Only T15 adds a migration (`4100`). |
| owner | T18 to T21 | Owner-gated. |

Parallel cards use linked worktrees. Status lines in `tasks.json` and the tracker are updated at merge, one pull request at a time.

## 5. Acceptance criteria

### AC-01 — The signed-in production portal shows the demo shell

Navigation, project switcher, task switcher, Overview, Board and Task work on real projects and tasks. Sign-in and owner claim stay.

### AC-02 — No mock data in production

A missing value or action shows an empty or disabled state with a short reason. No fixture, simulation control or demo API call runs.

### AC-03 — Demo mode is unchanged

`tools/demo.sh` and the existing prototype specs behave as before.

### AC-04 — Run view

A task's graph, step states, artifacts and attempt history come from the run.

### AC-05 — Task and run control

The owner creates, edits, queues, starts, cancels and reruns from the demo screens.

### AC-06 — Account

Identity, role, language and display preferences.

### AC-07 — Releases

Environments lists release candidates and observations per target.

### AC-08 — Projects

The owner adds a project and switches between projects.

### AC-09 — Workflow builder

Read and publish immutable revisions; active runs keep theirs.

### AC-10 — Agents

Read and publish role profiles without widening tools or budget.

### AC-11 — Metrics

Usage and cost from recorded attempts; unknown stays unknown.

### AC-12 — Audit trail

Paged project events without payloads.

### AC-13 — Members

The owner lists and manages observers.

### AC-14 — Incidents

Monitoring lists release incidents.

### AC-15 — Targets

The owner registers release targets; no credential or approval rule changes.

### AC-16 — Integration status

Cluster settings reports configured state without values.

### AC-17 — Task budget

A saved limit reaches the next run.

### AC-18 — Parity check

Every navigation entry matches the demo or names why not.

### AC-19 — Agent questions

A plan for questions, rework and clarification.

### AC-20 — Live capabilities

Agents, analyst, Telegram, repository provisioning, telemetry and cluster inspection are enabled with owner authorization.

## 6. Verification

Each card names its unit, mocked Playwright and focused route tests. Long end-to-end suites are run by the owner. See the [tracker](tasks/tracker.md).
