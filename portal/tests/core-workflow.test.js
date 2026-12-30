import { test } from "node:test";
import assert from "node:assert/strict";
import { createClient } from "../src/api/client.ts";
import { createCoreSource } from "../src/data/core-source.js";
import { toCore, toDemo, addBlock, blockProblem } from "../src/data/core/workflow.js";
import { DEFAULT_GRAPH, DELIVERY_GRAPH } from "./core-workflow.data.js";
import { MEMBER, PROJECTS } from "./core-mock.js";

test("the default and the delivery graph survive the round trip", () => {
  for (const graph of [DEFAULT_GRAPH, DELIVERY_GRAPH]) {
    assert.deepEqual(toCore(toDemo(graph)), graph);
    // The canvas copies the draft before it edits it.
    assert.deepEqual(toCore(structuredClone(toDemo(graph))), graph);
  }
});

test("blocks carry the dependencies of the next edges", () => {
  const draft = toDemo(DEFAULT_GRAPH);
  const block = (id) => draft.find((n) => n.id === id);
  assert.deepEqual(block("join_dev_qa").deps, ["developer", "qa"]);
  assert.deepEqual(block("developer").deps, ["analysis"]);
  assert.equal(block("developer").agent, "dev");
  assert.equal(block("oracle_review").agent, "oracle");
  assert.equal(block("approval").agent, "human");
  assert.equal(block("oracle_gate").name, "oracle_gate");
});

test("a palette block becomes an agent node of its role with a new key", () => {
  const draft = toDemo(DEFAULT_GRAPH);
  const added = addBlock(draft, "qa", "UI testing", ["analysis"]);
  assert.equal(added.id, "qa_2");
  const node = toCore([...draft, added]).nodes.at(-1);
  assert.deepEqual(node, { key: "qa_2", kind: "agent", title: "UI testing", role: "qa", config: {} });
  assert.equal(addBlock(draft, "dev", "Development", []).core.role, "developer");
});

test("an empty title or a cycle is named before anything is drawn", () => {
  const draft = toDemo(DEFAULT_GRAPH);
  assert.equal(blockProblem(draft), null);
  assert.ok(blockProblem(draft.map((n) => (n.id === "context" ? { ...n, name: " " } : n))));
  assert.ok(blockProblem(draft.map((n) => (n.id === "context" ? { ...n, deps: ["deploy"] } : n))));
});

const answer = (status, body) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

function source({ workflow, post, seen = [] } = {}) {
  const fetchImpl = async (path, init = {}) => {
    seen.push({ path, method: init.method ?? "GET", body: init.body });
    if (path === "/api/v1/auth/session") return answer(200, MEMBER);
    if (path === "/api/v1/projects") return answer(200, { projects: PROJECTS });
    if (path.endsWith("/tasks")) return answer(200, { tasks: [] });
    if (path === "/api/v1/projects/p1/workflow") {
      if (init.method === "POST") return post();
      return workflow ?? answer(200, { revision: 4, graph: DEFAULT_GRAPH });
    }
    return answer(404, { error: { code: "not_found", message: "no" } });
  };
  return createCoreSource(createClient({ fetchImpl }));
}
const view = { page: "builder", id: null, projectId: "p1" };
const host = (failed) => ({ account: {}, reload: async () => {}, fail: (m) => failed.push(m) });

test("the builder loads the published graph and its revision", async () => {
  const core = source();
  assert.equal(core.unavailable("builder"), null);
  const { data } = await core.load(view);
  assert.equal(data.projects[0].version, 4);
  assert.deepEqual(toCore(data.projects[0].graph), DEFAULT_GRAPH);
});

test("publishing sends the base revision and returns the new one", async () => {
  const seen = [];
  const core = source({ seen, post: () => answer(201, { revision: 5, graph: DEFAULT_GRAPH }) });
  const { data } = await core.load(view);
  const revision = await core.actions(host([])).publishWorkflow("p1", data.projects[0].graph, 4);
  assert.equal(revision, 5);
  const sent = JSON.parse(seen.find((r) => r.method === "POST").body);
  assert.deepEqual(sent, { expected_revision: 4, graph: DEFAULT_GRAPH });
});

test("a refused publish shows what the core said", async () => {
  const failed = [];
  const core = source({
    post: () => answer(422, { error: { code: "invalid_graph", message: "no start node" } }),
  });
  const { data } = await core.load(view);
  assert.equal(await core.actions(host(failed)).publishWorkflow("p1", data.projects[0].graph, 4), false);
  assert.match(failed.at(-1), /no start node/);
});

test("a project without a workflow says so", async () => {
  const core = source({ workflow: answer(404, { error: { code: "workflow_not_found", message: "no" } }) });
  const { data } = await core.load(view);
  assert.equal(data.projects[0].workflowMissing, true);
  assert.equal(data.errors.builder, undefined);
});
