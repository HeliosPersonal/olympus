// Shapes of the Rust API (`/api/v1/**`) that the Rust run screen reads. Types only the
// first task start, status, attempt and artifact reads (ARCH-04).

/** Placeholder source revision; resolving a real one belongs to agent-delivery. */
export const FIXTURE_SOURCE_REVISION = "0123456789abcdef0123456789abcdef01234567";

export type RunStatusName = "running" | "blocked" | "cancelling" | "succeeded" | "failed" | "cancelled";

export type ProjectSummary = { id: string; slug: string; name: string };

export type LatestRun = {
  id: string;
  status: RunStatusName;
  status_reason: string | null;
  workflow_revision: number;
};

/** The most tasks one list request returns. */
export const TASK_LIST_LIMIT = 100;

export type TaskState = "draft" | "backlog" | "running" | "blocked" | "ready_for_release" | "done" | "cancelled";

export type TaskFilter = { state?: TaskState; q?: string; order?: "key" | "backlog" };

export type TaskBrief = {
  schema_version: number;
  expected_result: string;
  acceptance_criteria: string[];
  notes: string;
};

export type TaskEditBody = { expected_revision: number; title: string; brief: TaskBrief };

export type TaskQueueBody = { priority: number; before_task_id?: string };

export type TaskStartBody = {
  expected_task_revision: number;
  source_revision: string;
  budget?: StartRunBody["budget"];
  route?: StartRunBody["route"];
  role_policy?: StartRunBody["role_policy"];
};

export type RunCancelResult = {
  outcome: "requested" | "already_requested";
  run_status: "cancelling" | "cancelled";
};

export type RerunResult = { run_id: string; step_id: string; iteration: number };

export type TaskReadView = {
  id: string;
  project_id: string;
  task_key: string;
  revision: number;
  title: string;
  brief: unknown;
  latest_run: LatestRun | null;
  state: TaskState;
  queueable: boolean;
  priority: number;
  queue_position: number | null;
  budget_usd_micros?: number | null;
  created_at: string;
  updated_at: string;
  cost_usd_micros?: number | null;
  cost_usage?: Breakdown;
};

export type RunView = {
  id: string;
  project_id: string;
  task_id: string;
  task_revision: number;
  workflow_key: string;
  workflow_revision: number;
  workflow_revision_id: string;
  source_revision: string;
  semantics_version: number;
  status: RunStatusName;
  status_reason: string | null;
  created_at: string;
  updated_at: string;
};

export type StepView = {
  id: string;
  node_key: string;
  node_kind: string;
  iteration: number;
  status: string;
  status_reason: string | null;
};

export type AttemptView = {
  id: string;
  step_id: string;
  node_key: string;
  attempt_no: number;
  iteration: number;
  status: string;
  failure_class: string | null;
  worker_id: string;
  started_at: string;
  finished_at: string | null;
};

export type DeliveryEvidence = {
  run_id: string;
  branches: {
    role: "developer" | "qa";
    branch: string;
    base_sha: string;
    head_sha: string | null;
  }[];
  verdicts: {
    id: string;
    outcome: "pass" | "fail" | "environment";
    brief_revision: number;
    developer_sha: string;
    qa_sha: string;
    composed_tree_sha: string;
    status: "current" | "invalidated";
    reasons: ("criteria_superseded" | "developer_sha_changed" | "qa_sha_changed")[];
    evidence_artifact_id: string;
  }[];
};

export type ArtifactView = {
  id: string;
  project_id: string;
  run_id: string;
  step_id: string | null;
  attempt_id: string | null;
  name: string;
  media_type: string;
  size_bytes: number;
  sha256: string;
  created_at: string;
};

export type ApprovalState =
  | "ready_for_approval"
  | "approved"
  | "deploying"
  | "deployed"
  | "blocked"
  | "rejected"
  | "expired"
  | "revoked"
  | "superseded"
  | "deploy_failed";

export type ApprovalSubject = {
  target: string;
  image_digest: string;
  source_sha: string;
  verification_revision: string;
};

export type ApprovalView = {
  node_key: string;
  state: ApprovalState;
  subject: ApprovalSubject | null;
  verdict: { qualified: boolean; reasons: string[] } | null;
  approval_id: string | null;
  decided_by: string | null;
  decided_at: string | null;
  expires_at: string | null;
  operation: { key: string; state: string } | null;
  /** Present only for a rollback. */
  rollback?: { from_digest: string; migrations_added: number; infisical_compatible: boolean };
};

export type SessionState =
  | {
      state: "member";
      member: { id: string; display_name: string; role: "owner" | "observer" };
      csrf_token: string;
      auth_time: string;
      expires_at: string;
    }
  | { state: "unclaimed"; csrf_token: string };

export type StartRunBody = {
  task_id: string;
  expected_task_revision: number;
  workflow_key?: string;
  expected_workflow_revision?: number;
  source_revision: string;
  role_policy: { schema_version: number; roles: Record<string, unknown> };
  budget: {
    schema_version: number;
    max_wall_clock_ms: number;
    max_attempts_per_step: number;
    max_cost_usd_micros: number | null;
  };
  route: { schema_version: number; kind: string; targets: string[] };
};

export type StartRunResult = {
  run: Omit<RunView, "status_reason" | "updated_at">;
  steps: Omit<StepView, "status_reason">[];
  replayed: boolean;
};

export type RunDetail = { run: RunView; steps: StepView[] };

export type ApiErrorBody = {
  error: { code: string; message: string; current_revision?: number; reauth_url?: string };
};

export type NodeStateName =
  | "pending"
  | "ready"
  | "running"
  | "waiting"
  | "succeeded"
  | "failed"
  | "rejected"
  | "blocked"
  | "cancelled";

export type GraphNodeDef = { key: string; kind: string; title: string; role: string | null };

export type GraphEdgeDef = { from: string; to: string; kind: "next" | "rework"; max_iterations: number | null };

export type GraphDef = { schema_version: number; nodes: GraphNodeDef[]; edges: GraphEdgeDef[] };

export type GraphNodeState = {
  node_key: string;
  state: NodeStateName;
  iteration: number;
  attempt_count: number;
  is_active: boolean;
  iterations: { iteration: number; step_id: string; status: string }[];
  rework: { max_iterations: number; used: number } | null;
  join: { required: number; succeeded: number } | null;
};

/** What is known of some attempts. A sum is `null` when nothing is known; the counts say what is missing. */
export type Breakdown = {
  input_tokens: number | null;
  output_tokens: number | null;
  api_equivalent_usd_micros: number | null;
  allocated_share_usd_micros: number | null;
  incomplete_attempts: number;
  unpriced_attempts: number;
  unshared_attempts: number;
  pricing_revisions: number[];
};

export type PullRequestCost = { number: number; url: string; usd_micros: number | null; usage?: Breakdown };

export type RunGraph = {
  run: {
    id: string;
    status: RunStatusName;
    status_reason: string | null;
    workflow_key: string;
    workflow_revision: number;
    semantics_version: number;
    updated_at: string;
  };
  graph: GraphDef;
  nodes: GraphNodeState[];
  cost: {
    task_usd_micros: number | null;
    run_usd_micros: number | null;
    pull_requests: PullRequestCost[];
    task_usage?: Breakdown;
    run_usage?: Breakdown;
  };
};

export type InboxKind = "human_decision" | "production_approval" | "rollback_approval" | "blocked_run" | "quota_parked";

export type InboxAction = "decide" | "open_portal_approval" | "resume_run" | "resume_now" | "rerun_step" | "cancel_run";

/** One pending decision. An observer gets it redacted: the decision detail is null and `actions` empty. */
export type InboxItem = {
  id: string;
  kind: InboxKind;
  project_id: string;
  project_slug: string;
  task_id: string;
  task_key: string;
  task_title: string | null;
  run_id: string;
  step_id: string | null;
  node_key: string | null;
  iteration: number | null;
  approval_scope: string | null;
  reason: string | null;
  since: string;
  deadline: string | null;
  actions: InboxAction[];
  deep_link: string;
  redacted: boolean;
};

export type InboxPage = { items: InboxItem[]; total: number };

export type BindingState = "pending" | "active" | "revoked";

export type TelegramBinding = {
  id: string;
  state: BindingState;
  telegram_user_id: number;
  telegram_name: string;
  created_at: string;
  confirmed_at: string | null;
  revoked_at: string | null;
};

export type ChannelState = {
  state: "unknown" | "ok" | "degraded" | "unavailable";
  reason: string | null;
  updated_at: string;
};

export type BindingStatus = { binding: TelegramBinding | null; channel: ChannelState };

export type LinkCode = { code: string; expires_at: string; start_url: string | null };

export type BotPreferences = {
  locale: "en" | "uk";
  timezone: string;
  quiet_start: string;
  quiet_end: string;
  digest_time: string;
};

export type PauseStatus = { paused: boolean; paused_at: string | null; cap: number };
export type ResumeAllResult = { outcome: "resumed" | "not_paused"; cap: number };
export type ResumeRunResult = { outcome: "resumed" | "held_again"; run_status: string; reason: string | null };

export type IntakeStatus =
  | "processing"
  | "awaiting_reply"
  | "brief_ready"
  | "review_required"
  | "manual_edit"
  | "failed"
  | "closed";

export type IntakeMessage = {
  id: string;
  author_kind: "owner" | "analyst";
  author_id: string | null;
  text: string;
  created_at: string;
};

export type IntakeThread = { id: string; state: "open" | "resolved"; messages: IntakeMessage[] };
export type IntakeField = { field: string; before: unknown; after: unknown };
export type IntakeChange = { job_id: string; reply_id: string | null; revision: number; fields: IntakeField[] };
export type IntakeProposal = { id: string; expected_revision: number; fields: IntakeField[] };
export type IntakeJob = { id: string; attempt: number; failure_code: string | null };

export type IntakeView = {
  source_text: string;
  status: IntakeStatus;
  active_job: IntakeJob | null;
  threads: IntakeThread[];
  changes: IntakeChange[];
  proposal: IntakeProposal | null;
};

export type IntakeReceipt = { task: TaskReadView; intake: IntakeView };
export type ReplyReceipt = { message: IntakeMessage; job_id: string };
export type JobAttempt = { job_id: string; attempt: number };

export type IntakeMention = {
  id: string;
  task_id: string;
  thread_id: string;
  message_id: string;
  created_at: string;
};
