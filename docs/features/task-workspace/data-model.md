# Data and task state — Workspace

| Concept | Keys and attributes | Invariants |
|---|---|---|
| Task | Stable opaque `taskId`, `projectId`, current revision and queue state. | A task belongs to one project. Resource identifiers never replace authorization. |
| Task revision | Task ID, increasing `revision`, intake mode, form data, actor and timestamp. | Append-only. A run pins the selected task revision. Unsupported mode fields are rejected, partial mode payload can remain draft. |
| Transition and request receipt | Task ID, state transition, request key, expected revision, actor, reason and time. | Scope by project/actor and operation, distinguish exact replay from changed payload, refuse stale commands. |
| Evidence link | Task, run, authority type and identifier, evidence revision and availability. | Authorized run, stage, attempt, candidate and project relationship. Link carries references only and resolves authoritative evidence at read time. |
| Rehearsal record | Stable legacy task ID, source archive reference and existing fixture project binding. | Simulation remains separate from live task, approval and operational result. |

| User-visible state | Source of transition or projection |
|---|---|
| Draft | Owner saves a task revision without the full queue gate. |
| Backlog | Owner queues a valid revision. Start eligibility is recomputed from current project and workflow prerequisites. |
| Running | Durable execution creates the authorized pinned run and reports active progress. |
| Blocked | Durable execution or release authority reports a blocking outcome or unresolved evidence. Reason, actor and safe next action are displayed. |
| Ready for release | Verified prerequisite for the configured release gate and exact candidate is currently eligible. A replacement or expiry removes readiness. Manual production authorization stays separate. |
| Completed | The configured workflow finishes with verified terminal result, e.g. staging-only accepted or authorized production rollout and observation completed under policy. |

Failure, rejected, canceled and superseded outcomes can appear in history. None implies readiness or completion. Reopening or creating a follow-up is a separate task action and never rewrites completed evidence.
