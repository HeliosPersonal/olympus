# Tracker — Production portal parity

| ID | Assignment | Repository | Execution | Status | Evidence / blocker |
|---|---|---|---|---|---|
| T1 | [Serve the demo shell in production from a core data source](t1.md) | `olympus` | `fixture-only` | done | Group `alone`. Production renders the demo shell on core data; 49 unit and 71 prototype Playwright tests pass. |
| T2 | [Show the real run of a task: graph, steps, attempts, artifacts and history](t2.md) | `olympus` | `fixture-only` | done | Group `wave-1`. The Task screen shows the run's graph, inspector, artifacts and attempt history; 55 unit and 77 prototype Playwright tests pass. |
| T3 | [Create, edit, queue, start and cancel tasks from the demo screens](t3.md) | `olympus` | `fixture-only` | done | Group `wave-1`. The New task dialog and the Task screen drive the real task and run routes; 54 unit and 81 prototype Playwright tests pass, 1 skipped. |
| T4 | [Show the real account, preferences and permissions](t4.md) | `olympus` | `fixture-only` | done | Group `wave-1`. Account shows the core member, session end and preferences; 51 unit and 76 prototype Playwright tests pass. |
| T5 | [Show releases and deployment targets from the release records](t5.md) | `olympus` | `fixture-only` | done | Group `wave-1`. Environments lists release candidates, observations and rollbacks per target from core; 49 unit and 77 prototype Playwright tests, typecheck and build pass. |
| T6 | [Add a project from the portal and switch between projects](t6.md) | `olympus` | `fixture-only` | done | Group `wave-1`. The portal adds a project by name and slug, selects it and lists it; backend in PR #196, UI on branch `task/portal-parity-t6-ui`. 55 unit and 79 prototype Playwright tests pass. |
| T7 | [Read and publish workflow revisions in the builder](t7.md) | `olympus` | `fixture-only` | done | Group `wave-2`. The builder reads and publishes the default workflow of the project on branch `task/portal-parity-t7`; 7 route tests and mocked specs pass. |
| T8 | [Read and publish role profiles](t8.md) | `olympus` | `fixture-only` | done | Group `wave-3`. The Agents screen reads and publishes role profiles on branch `task/portal-parity-t7`; 4 route tests and mocked specs pass. |
| T9 | [Show real usage and cost in Metrics and task metrics](t9.md) | `olympus` | `fixture-only` | done | Group `wave-4`. Metrics, Overview spend and task metrics read recorded attempt usage through `GET …/usage` on branch `task/portal-parity-t9`; 3 route tests and mocked specs pass. |
| T10 | [List project events in the Audit trail](t10.md) | `olympus` | `fixture-only` | done | Group `wave-5`. The Audit trail pages the execution history and audit events through `GET …/events` without payloads on branch `task/portal-parity-t9`; 3 route tests and mocked specs pass. |
| T11 | [List and manage observers on the Access screen](t11.md) | `olympus` | `fixture-only` | done | Group `wave-6`. The owner lists, adds, rescopes and revokes observers on the Access screen on branch `task/portal-parity-t11`; 5 route tests and mocked specs pass. |
| T12 | [Show release incidents in Monitoring](t12.md) | `olympus` | `fixture-only` | done | Group `wave-7`. Monitoring lists release incidents through `GET …/incidents` on branch `task/portal-parity-t11`; 2 route tests and mocked specs pass. |
| T13 | [Register and edit deployment targets in environment settings](t13.md) | `olympus` | `fixture-only` | done | Group `wave-8`. Environment settings registers and edits release targets through `…/release-targets` on branch `task/portal-parity-t13`; 4 route tests and mocked specs pass. |
| T14 | [Report integration status in Cluster settings](t14.md) | `olympus` | `fixture-only` | done | Group `wave-9`. Cluster settings shows integration names and states from `GET /api/v1/integrations` on branch `task/portal-parity-t13`; 4 route tests and mocked specs pass. The production ingress does not route that path yet. |
| T15 | [Save a task budget and use it at start](t15.md) | `olympus` | `fixture-only` | todo | Group `wave-10`. |
| T16 | [Check every screen against the demo](t16.md) | `olympus` | `fixture-only` | todo | Group `alone`. |
| T17 | [Plan agent questions, rework and clarification on a running step](t17.md) | `olympus` | `planning-only` | todo | Group `alone`. |
| T18 | [Turn on agent runs in production](t18.md) | `helios` | `owner-gated-production` | todo | Group `owner`. |
| T19 | [Turn on the free-text analyst and the Telegram bot](t19.md) | `helios` | `owner-gated-production` | todo | Group `owner`. |
| T20 | [Bind a repository and provision a new project](t20.md) | `helios` | `owner-gated-production` | todo | Group `owner`. |
| T21 | [Connect telemetry, the cluster assistant and triage](t21.md) | `helios` | `owner-gated-production` | todo | Group `owner`. |
