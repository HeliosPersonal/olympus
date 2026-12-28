# Free-text task intake implementation contract

[T16](tasks/t16.md) · [AC-16](spec.md#ac-16--create-and-refine-task-drafts-from-free-text)

## Portal flow

1. The owner chooses **Form** or **Free text** in task creation. Form keeps the existing structured fields. Switching modes retains unsent input in each mode until the form closes.
2. Free text accepts 1–8,000 Unicode scalar values after trimming for validation. Save the original text verbatim, reject NUL, and create one draft immediately. Use the first nonblank line, trimmed and truncated to 200 characters, for the provisional title. Show the draft with **Preparing brief**.
3. The analyst can draft the title, context (existing `brief.notes`), expected result and acceptance criteria. Keep assumptions visible in context. Ask one question at a time for decisions that materially affect the brief. If a valid brief has no open question, show **Brief ready**.
4. An agent question opens a thread and mentions the submitting owner by Olympus account ID. Show a portal notification with a stable task-and-thread link. The owner replies in the thread without tagging the agent again. Show the resulting field changes and link to the triggering reply. The result can resolve the thread or append one follow-up to the same thread.
5. The owner can still edit the draft. A conflicting agent edit appears as a proposed change with **Apply** and **Dismiss**. On a failed analysis, the original text and replies remain available and the owner can retry. The owner queues and starts the task through the existing controls.

## Persistence and processing

Use `project_id` and `task_id` throughout and reuse the append-only `task_revision` history. Extend storage with an additive migration; use UUIDs for intake records, threads, messages, jobs and mentions and timezone-aware timestamps. The port exposes these operations in task scope. Reuse the project task-key lock before creating a draft and before checking creation idempotency. For mutations against an existing task, acquire its task row lock before modifying intake state, and preserve the existing project-before-task lock order in lifecycle paths.

| Record | Key data and constraints |
|---|---|
| Intake | Unique task, submitting account, original text, creation idempotency key and request body, created time. Unique creation key by project and owner. |
| Thread | Task, state (`open`, `resolved`), created time. At most one open thread per task. |
| Message | Thread, source (`owner`, `analyst`), actor ID for owner, body, created time. Unique owner reply key per scoped thread and actor. Agent questions have one originating job and at most one mention per job and recipient. |
| Job | Task, optional triggering reply, base revision, relevant conversation cutoff, state, attempt, lease token and expiry, validated result or failure code, created and updated times. At most one queued or running job per task. A repeated delivery commits only for the current lease token and active attempt. |
| Change | Originating job, base and resulting revision, field names and before/after values, and optional review state. An unresolved conflict has a single proposal; status becomes applied or dismissed once the owner acts. |
| Mention | Recipient, analyst message, created time and optional read time. Scope the read and mark-read operations to that account and project. |

The migration names the tables `task_intake`, `task_intake_thread`, `task_intake_message`, `task_intake_job`, `task_intake_change` and `task_intake_mention` in the `olympus` schema. Each table carries `project_id uuid` and `task_id uuid` with a composite foreign key to the task. Use scoped foreign keys for thread, message and job references. Represent lifecycle values as constrained text, `attempt` and revision numbers as positive integers, lease token as nullable UUID, and structured input, result and diffs as JSONB. Keep payloads out of general audit and metrics. Classify `task_intake` and `task_intake_message` as append-only and use the existing immutability trigger and INSERT/SELECT grants. Classify threads, jobs, changes and mentions as mutable with INSERT/SELECT/UPDATE. The backup role has SELECT on each table. Verify classification in the existing schema test.

Put shared validation and the analyst packet in `crates/olympus-domain/src/tasks/intake.rs`. Put `TaskIntakeStore` and its request/view records in `crates/olympus-app/src/tasks/intake.rs`. Implement the port in `crates/olympus-postgres/src/tasks/intake.rs` with its SQL split into same-directory modules if needed. Use the existing `ProjectId`, `TaskId`, `MemberId` and `TaskError`; use UUIDs for intake child IDs. The signatures below describe the async port inputs and successful outputs. `TaskScope` holds the project and task IDs, and `OwnerScope` adds the authenticated member ID.

| Store operation | Input and output |
|---|---|
| `submit` | `(ProjectId, MemberId, key: Uuid, text: String, locale: String) -> IntakeReceipt` |
| `read` | `(OwnerScope) -> IntakeView` |
| `reply` | `(OwnerScope, thread: Uuid, key: Uuid, text: String) -> ReplyReceipt` |
| `retry` | `(OwnerScope, job: Uuid, expected_attempt: u8) -> JobAttempt` |
| `resolve_proposal` | `(OwnerScope, proposal: Uuid, action: ProposalAction, expected_revision: i32) -> IntakeReceipt` |
| `unread_mentions`, `read_mention` | `(ProjectId, MemberId) -> Vec<MentionView>` and `(ProjectId, MemberId, mention: Uuid) -> ()` |
| `claim_next`, `expire_leases` | `() -> Option<ClaimedAnalysis>` and `() -> u64`; use the injected clock. |
| `complete`, `fail` | `(TaskScope, JobAttempt, lease: Uuid, AnalystOutput) -> ()` and `(TaskScope, JobAttempt, lease: Uuid, FailureCode) -> ()`; stale claims are no-ops. |

`IntakeReceipt` holds the existing `TaskView` and `IntakeView`. `ReplyReceipt` holds the message view and job ID. `JobAttempt` is the job UUID and attempt number. `ClaimedAnalysis` adds scope, token and captured `AnalystInput`. `ProposalAction` is Apply or Dismiss. `TaskIntakeStore` returns `Result<_, TaskError>` for all operations. The async `TaskAnalyst` port added by T19 takes `AnalystInput` and returns `Result<AnalystOutput, FailureCode>`. Failure codes are `timeout`, `invalid_output`, `provider_unavailable` and `lease_expired`.

Submission plus initial job and reply plus follow-up job each commit in one transaction. Retry with the same idempotency key and payload returns the original resource. The same key with changed text returns `409`. Reply during processing or conflict review returns `409` and the portal keeps the typed text. Accept new replies only for an open thread. Check idempotent replay before checking current job or thread state. Keep owner replies between 1 and 4,000 scalars after trimming and apply the existing brief validators to agent output.

The analyst input has schema version 1, source text, captured brief, locale and messages through the job's conversation cutoff. The output has schema version 1, a patch of optional `title`, `notes`, `expected_result` and `acceptance_criteria`, and an optional plain-text `question` up to 1,000 scalars. An incomplete brief requires a question. Empty patches are allowed for a valid final brief or when asking a question. Reject unknown keys, invalid text, unsupported schema versions and invalid merged briefs before committing. A versioned analyst adapter receives task data only, with no repository, deployment, approval or direct-write tools.

Apply a patch field by field against the captured revision and the current task. If every affected field is unchanged since capture or already equals the proposed value, apply the effective diff in a new revision. Unrelated owner edits survive. Any conflicting field holds the whole result, including a proposed follow-up question, for review. Apply checks the current revision supplied by the owner; on a second concurrent edit require a refresh. Dismiss keeps owner values and discards the held question. If the current thread is still open, return to `awaiting_reply`. Otherwise derive `brief_ready` from the saved brief's completeness or show `manual_edit` until the owner completes the brief. Record zero effective field changes as a completed result without incrementing the revision. Complete the result, revision, message and mention atomically.

Claim queued jobs with a 90-second lease and a 60-second adapter deadline. An expired lease transitions to failed; the worker's late result is discarded. Manual retry reuses the captured input with a fresh attempt and token, up to three attempts per job. Provider timeout, malformed output and unavailable provider leave the draft intact and expose stable failure codes. Once the task leaves draft, cancel pending analysis and supersede open proposals and questions. A late result cannot mutate the task or a run snapshot.

## HTTP contract

All paths below are relative to `/api/v1/projects/{project_id}/tasks`. Use existing session/CSRF middleware and task authorization. Require `Idempotency-Key` as a UUID on create and reply. Render user and agent text as plain text. Recheck that the signed-in member is the submitting owner on intake, thread and proposal operations. The existing project membership gate also applies to the per-account mention feed. Intake text, comments and mentions are owner-only in this slice. An observer can still read the existing task summary with its existing redaction. Nonmembers or mismatched task, thread, job, proposal or mention IDs receive `404`. An observer requesting an intake write or read in an authorized project receives `403`. Malformed inputs receive `422`; stale revision, closed thread, exhausted retry or non-draft updates receive `409`.

| Method and suffix | Input and successful response |
|---|---|
| `POST /free-text` | `{text}` → `201 {task, intake}`, including on a replay. Resolve locale from the signed-in owner's preferences with the current portal default as fallback. |
| `GET /{task_id}/intake` | `200 {source_text, status, active_job, threads, changes, proposal}`. Return `404` for a task with no free-text intake. |
| `POST /{task_id}/intake/threads/{thread_id}/replies` | `{text}` → `202 {message, job_id}`, including on a replay. |
| `POST /{task_id}/intake/jobs/{job_id}/retry` | `{expected_attempt}` → `202 {job_id, attempt}`. A repeated expected attempt returns the already-created attempt only if it is exactly one behind the current attempt; any earlier attempt returns `409`. |
| `POST /{task_id}/intake/proposals/{proposal_id}/resolve` | `{action:"apply"|"dismiss", expected_revision}` → `200 {task, intake}`. |
| `GET /intake-mentions` | `200 {items}`. Return unread mentions for the signed-in account in this project, newest first, at most 50. |
| `POST /intake-mentions/{mention_id}/read` | Empty body → `204`, including on a replay. |

Use decimal task revisions and UUIDs serialized as strings. Each `thread` has `id, state, messages`. Each message has `id, author_kind, author_id, text, created_at`; `author_id` is the member UUID for an owner and null for the analyst. `author_kind` is `owner` or `analyst`. Each change has `job_id, reply_id, revision, fields`, where `fields` contains `{field, before, after}` records. A proposal has `id, expected_revision, fields` and is nullable. Active jobs contain `id, attempt, failure_code` and are nullable. Mention items contain `id, task_id, thread_id, message_id, created_at`. Each timestamp uses UTC RFC 3339. The source reply ID is null on initial analysis.

The intake status is `processing`, `awaiting_reply`, `brief_ready`, `review_required`, `manual_edit`, `failed` or `closed` (task left draft). Thread views include IDs, state and ordered messages with IDs, author and times. Change views include job and triggering reply, revision, and per-field old/new values. Include `failure_code` on a failed job and the current attempt for retry. The portal uses its existing polling conventions, refreshing only visible processing drafts and unread mentions.

## Delivery sequence

- [T17](tasks/t17.md) implements storage, atomic state transitions and domain validation.
- [T18](tasks/t18.md) exposes the scoped HTTP contract. [T19](tasks/t19.md) adds worker processing and a deterministic adapter for fixtures. These two can be prepared from the common contract after T17.
- [T20](tasks/t20.md) connects the portal to the Rust API and proves the full threaded flow with PostgreSQL and a fixture analyst.
- [T21](tasks/t21.md) plans the live analyst adapter and its separately authorized enablement. Its first choice is the approved Claude runtime in a text-only configuration, subject to confirming isolation and provider access. The fixture sequence needs no provider credential.
- [T22](tasks/t22.md) plans owner-initiated questions anywhere in the discussion after the threaded flow. An explicit `@business-analyst` mention starts a conversation. A question can receive a plain answer, a relevant draft update, or a request for clarification. Keep the same attribution, revision checks and project scope.
