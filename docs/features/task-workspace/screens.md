# Screens — Task workspace

| Screen and stable route | Interaction | States and evidence |
|---|---|---|
| Portfolio `/workspaces/{workspaceId}/projects` | Type-to-filter switcher and arrow-key selection; show current project. | Empty, loading, same-name alias evidence, unavailable project. |
| Backlog `/projects/{projectId}/tasks` | Filter and search status, open drafts or task, create new. | Pending and completed groups, focused current item, observer view and failed list. |
| Intake `/projects/{projectId}/tasks/new` or task draft | Mode tabs, keyboard-visible labels, validation summary, save/cancel/queue. | Partial draft, persisted, validation error, stale edit, destroyed unsaved changes confirmed by user. |
| Task `/projects/{projectId}/tasks/{taskId}` | State, task actions, revision and top-level evidence summary. | Ready proof, blocked reason, read-only, simulated history, task from other project unavailable. |
| Evidence `/projects/{projectId}/tasks/{taskId}/runs/{runId}` | Branch timeline and task-relative stage/attempt/artifact views, accessible back-links. | Healthy or blocked run, live or rehearsal, missing or revoked artifact, no-motion state updates. |
