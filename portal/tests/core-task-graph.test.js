import { test } from "node:test";
import assert from "node:assert/strict";
import { createClient } from "../src/api/client.ts";
import { createCoreSource } from "../src/data/core-source.js";
import { PROJECTS, task } from "./core-mock.js";
import { GRAPH, ATTEMPTS, ARTIFACTS, RUN_ID, node } from "./core-task-graph.data.js";

const answer = (status, body) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
const RUN = { id: RUN_ID, status: "running", status_reason: null, workflow_revision: 4 };
const TASK = task(1, { state: "running", latest_run: RUN });
const view = { page: "task", id: TASK.id, projectId: "p1" };

function core({ tasks = [TASK], graph = () => GRAPH, seen = [] } = {}) {
  const fetchImpl = async (path) => {
    seen.push(path);
    if (path === "/api/v1/projects") return answer(200, { projects: PROJECTS });
    if (path === "/api/v1/projects/p1/tasks") return answer(200, { tasks });
    const run = `/api/v1/projects/p1/runs/${RUN_ID}`;
    const body = graph();
    if (!body) return answer(500, { error: { code: "boom", message: "boom" } });
    if (path === `${run}/graph`) return answer(200, body);
    if (path === `${run}/attempts`) return answer(200, { attempts: ATTEMPTS });
    if (path === `${run}/artifacts`) return answer(200, { artifacts: ARTIFACTS });
    return answer(404, { error: { code: "not_found", message: "no" } });
  };
  return createCoreSource(createClient({ fetchImpl }));
}

test("every node state maps onto a step state of the demo graph", async () => {
  const cases = [
    ["pending", "agent", "waiting"],
    ["ready", "agent", "waiting"],
    ["cancelled", "agent", "waiting"],
    ["running", "agent", "active"],
    ["waiting", "human", "approval"],
    ["waiting", "wait", "waiting"],
    ["succeeded", "agent", "done"],
    ["failed", "agent", "failed"],
    ["rejected", "human", "failed"],
    ["blocked", "gate", "failed"],
  ];
  const graph = {
    ...GRAPH,
    graph: {
      schema_version: 1,
      edges: [],
      nodes: cases.map(([, kind], i) => ({ key: "n" + i, kind, title: "N" + i, role: null })),
    },
    nodes: cases.map(([state], i) => node("n" + i, state, { attempt_count: i })),
  };
  const { data } = await core({ graph: () => graph }).load(view);
  const { steps } = data.tasks[0];
  assert.deepEqual(
    cases.map((_, i) => steps["n" + i].state),
    cases.map((c) => c[2]),
  );
  assert.equal(steps.n3.attempt, 3);
});

test("nodes take the role or a fallback agent, and only next edges are dependencies", async () => {
  const { data } = await core().load(view);
  const [run] = data.tasks;
  assert.deepEqual(run.graph, [
    { id: "build", name: "Build", agent: "developer", deps: [] },
    { id: "review", name: "Review", agent: "reviewer", deps: ["build"] },
    { id: "approve", name: "Approve", agent: "human", deps: ["review"] },
    { id: "deploy", name: "Deploy", agent: "release", deps: ["approve"] },
  ]);
  assert.equal(run.version, 4);
});

test("files are the artifacts of the step and link to the core", async () => {
  const { data } = await core().load(view);
  const { steps } = data.tasks[0];
  assert.deepEqual(
    steps.build.files.map((f) => [f.name, f.href, f.attempt]),
    [
      ["diff.patch", "/api/v1/projects/p1/artifacts/a1", 1],
      ["notes.md", "/api/v1/projects/p1/artifacts/a2", 2],
    ],
  );
  assert.deepEqual(steps.review.files, []);
});

test("the log has one entry per attempt start and finish, in time order", async () => {
  const { data } = await core().load(view);
  assert.deepEqual(
    data.tasks[0].log.map((e) => [e.id, e.node, e.from, e.to, e.actor, e.attempt]),
    [
      ["t1-start", "build", "waiting", "active", "worker-1", 1],
      ["t1-finish", "build", "active", "failed", "worker-1", 1],
      ["t2-start", "build", "waiting", "active", "worker-2", 2],
      ["t2-finish", "build", "active", "done", "worker-2", 2],
      ["t3-start", "review", "waiting", "active", "worker-1", 1],
    ],
  );
  assert.equal(data.tasks[0].log[0].time, Date.parse("2026-01-01T10:00:00Z"));
  assert.equal(data.tasks[0].log[1].label, "Attempt 1 failed");
});

test("a task without a run, or another screen, reads no run", async () => {
  const seen = [];
  const { data } = await core({ tasks: [task(1)], seen }).load(view);
  assert.equal(data.tasks[0].graph, undefined);
  await core({ seen }).load({ ...view, page: "board" });
  assert.deepEqual(seen.filter((path) => path.includes("/runs/")), []);
});

test("a failed poll keeps the run already shown and reports the error", async () => {
  let graph = GRAPH;
  const source = core({ graph: () => graph });
  await source.load(view);
  graph = null;
  const { data } = await source.load(view);
  assert.equal(data.errors.task, "boom");
  assert.equal(data.tasks[0].graph.length, 4);
});
