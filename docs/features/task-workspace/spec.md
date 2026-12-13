---
status: Draft
workstream: W02
---

# Specification — Task workspace and evidence navigation

## 1. Context and objective

The owner needs one way to find a project, capture work, start it deliberately and inspect what happened. [PR-01, PR-04, PR-06, PR-12 and PR-13](../../prd.md) define the product outcomes. [W02](../../product-workstreams.md#w02--task-workspace-and-evidence-navigation) covers portfolio, intake, backlog and navigation. [Durable execution](../durable-execution/spec.md) owns run creation and execution. [Project onboarding](../project-onboarding/spec.md) owns repository registration, and [incident triage](../incident-triage/spec.md) owns deduplicated incident links. The workspace composes those records without replacing their authority.

## 2. Scope and roles

The owner creates, edits, queues and starts scoped tasks. An observer reads scoped portfolio, tasks and redacted evidence without mutating state. The coordinator and evidence authorities emit the run and delivery events behind derived workspace statuses. Workflow builder, production authorization, model selection, incident-cause analysis and browser-owned run progression are outside this package.

## 3. User stories and acceptance

| Story | Acceptance | Observable result |
|---|---|---|
| US-01 · Find the right project and task | AC-01 | Project switcher, backlog filters and stable links resolve scope by project identity. Two projects sharing a cluster remain distinct and an unrelated project or task is unavailable. |
| US-02 · Describe work by mode | AC-02 | Quick, structured feature, and defect/incident intake validate their required fields and preserve saved drafts. Cancel has no persisted effect on unsaved edits; redacted evidence and explicit mode are retained. |
| US-03 · Work from a consistent backlog | AC-03 | Revision-aware queue and edit operations reject stale or unrelated changes. An edit during an active run creates a newer task revision without modifying that run's original scope and input. |
| US-04 · Start and resume visibility | AC-04 | Only a scoped owner starts an eligible queued task through the canonical run endpoint. Replay returns one authorized run or a conflict without duplicate work. Closing the browser does not stop execution; reopening shows the same run and current affordances, including checkpoint and review feedback. |
| US-05 · Follow evidence both directions | AC-05 | Project, task, run, stage, attempt, artifact, release, environment and incident links preserve scope and attribution. Missing, revoked or cross-project evidence shows a scoped unavailable state and cannot certify a task as ready. |
| US-06 · Understand lifecycle and history | AC-06 | The same task distinguishes Draft, Backlog, Running, Blocked, Ready for release and Completed. A ready label links the canonical matching verdict, blocked explains recovery, and completed reflects the workflow's selected finish condition. Legacy simulated history remains labeled and cannot set a live result. |
| US-07 · Use the workspace accessibly | AC-07 | Owner and observer navigate the switcher, intake and evidence views with keyboard only across desktop and narrow browser widths. Expected focus and no-motion status updates remain consistent. Observer direct writes are denied regardless of the visible affordances. |

## 4. Quality and release gates

Pass the workspace portions of [PA-03 and PA-08](../../product-acceptance.md#end-to-end-acceptance) and the project separation in PA-02. Fixture cases include two projects, two roles, same-key and different-input replay, concurrent task edits, stale artifact revocation, interrupted browser and version-bound result projection. Real run execution and live release proof follow their owning packages and stay explicitly unverified when unavailable. No provider, deployment or approval writes originate from task workspace commands.

## 5. Design trace

[Architecture](sad.md) · [Flows](sequences.md) · [UX](ux-flows.md) · [Data](data-model.md) · [API](contracts/openapi.yaml) · [Test plan](test-plan.md) · [Task tracker](tasks/tracker.md)
