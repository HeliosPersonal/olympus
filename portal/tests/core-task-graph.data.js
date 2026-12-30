// Mocked answers of one run, shared by the unit and the Playwright tests of the Task screen.
export const RUN_ID = "r1";

export const node = (node_key, state, over = {}) => ({
  node_key,
  state,
  iteration: 0,
  attempt_count: 0,
  is_active: state === "running",
  iterations: [{ iteration: 0, step_id: "s-" + node_key, status: state }],
  rework: null,
  join: null,
  ...over,
});

export const GRAPH = {
  run: {
    id: RUN_ID,
    status: "running",
    status_reason: null,
    workflow_key: "delivery",
    workflow_revision: 4,
    semantics_version: 1,
    updated_at: "2026-01-01T11:00:00Z",
  },
  graph: {
    schema_version: 1,
    nodes: [
      { key: "build", kind: "agent", title: "Build", role: "developer" },
      { key: "review", kind: "agent", title: "Review", role: "reviewer" },
      { key: "approve", kind: "human", title: "Approve", role: null },
      { key: "deploy", kind: "gate", title: "Deploy", role: null },
    ],
    edges: [
      { from: "build", to: "review", kind: "next", max_iterations: null },
      { from: "review", to: "build", kind: "rework", max_iterations: 2 },
      { from: "review", to: "approve", kind: "next", max_iterations: null },
      { from: "approve", to: "deploy", kind: "next", max_iterations: null },
    ],
  },
  nodes: [
    node("build", "succeeded", { attempt_count: 2 }),
    node("review", "running", { attempt_count: 1 }),
    node("approve", "waiting"),
    node("deploy", "pending"),
  ],
  cost: { task_usd_micros: null, run_usd_micros: null, pull_requests: [] },
};

const attempt = (id, node_key, attempt_no, status, worker_id, started_at, finished_at) => ({
  id,
  step_id: "s-" + node_key,
  node_key,
  attempt_no,
  iteration: 0,
  status,
  failure_class: null,
  worker_id,
  started_at,
  finished_at,
});

export const ATTEMPTS = [
  attempt("t3", "review", 1, "started", "worker-1", "2026-01-01T10:30:00Z", null),
  attempt("t1", "build", 1, "failed", "worker-1", "2026-01-01T10:00:00Z", "2026-01-01T10:05:00Z"),
  attempt("t2", "build", 2, "succeeded", "worker-2", "2026-01-01T10:10:00Z", "2026-01-01T10:20:00Z"),
];

const artifact = (id, attempt_id, name) => ({
  id,
  project_id: "p1",
  run_id: RUN_ID,
  step_id: "s-build",
  attempt_id,
  name,
  media_type: "text/plain",
  size_bytes: 2048,
  sha256: "0".repeat(64),
  created_at: "2026-01-01T10:05:00Z",
});

export const ARTIFACTS = [artifact("a1", "t1", "diff.patch"), artifact("a2", "t2", "notes.md")];
