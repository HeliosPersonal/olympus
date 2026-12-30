import test from "node:test";
import assert from "node:assert/strict";
import { createClient } from "../src/api/client.ts";
import slice, { briefOf, queuePriority, priorityName } from "../src/data/core/task-actions.js";

const VALUES = { title: "Export", mode: "bug", brief: "Press export", criteria: " A file\n\n  Has rows \n", priority: "high" };

test("the dialog values become the brief of the core", () => {
  assert.deepEqual(briefOf(VALUES), {
    schema_version: 1,
    expected_result: "Press export",
    acceptance_criteria: ["A file", "Has rows"],
    notes: "Type: bug",
  });
});

test("priority names map to queue priorities and back", () => {
  assert.deepEqual(["high", "normal", "low"].map(queuePriority), [1, 3, 5]);
  assert.deepEqual([1, 2, 3, 4, 5].map(priorityName), ["high", "high", "normal", "low", "low"]);
});

function fake(editTask) {
  const calls = [];
  const client = {
    async createTask(projectId, title) {
      calls.push(["create", projectId, title]);
      return { id: "t9", revision: 1 };
    },
    async editTask(projectId, taskId, body) {
      calls.push(["edit", projectId, taskId, body.expected_revision, body.title]);
      return editTask(body);
    },
  };
  const actions = slice.actions({ client, raw: { tasksByProject: {} }, reload: async () => {}, fail() {} });
  return { calls, actions };
}

test("create is followed by an edit with the created revision", async () => {
  const { calls, actions } = fake(async () => ({ id: "t9" }));
  assert.equal(await actions.createTask("p1", VALUES), "t9");
  assert.deepEqual(calls, [["create", "p1", "Export"], ["edit", "p1", "t9", 1, "Export"]]);
});

test("a failed edit keeps the draft, and the retry does not create a second one", async () => {
  let fail = true;
  const { calls, actions } = fake(async () => {
    if (fail) throw new Error("refused");
    return { id: "t9" };
  });
  const error = await actions.createTask("p1", VALUES).catch((e) => e);
  assert.equal(error.message, "refused");
  assert.equal(error.draft.id, "t9");
  fail = false;
  assert.equal(await actions.createTask("p1", { ...VALUES, draft: error.draft }), "t9");
  assert.equal(calls.filter(([name]) => name === "create").length, 1);
});

test("the slice names the actions it implements", () => {
  for (const name of ["createTask", "queueTask", "startTask", "cancelTask", "rerunFromStep", "setBudget"]) {
    assert.ok(slice.can.includes(name), name);
  }
});

test("a retry clears a limit that the first try saved", async () => {
  let fail = true;
  const limits = [];
  const client = createClient({
    async fetchImpl(url, init = {}) {
      const path = String(url);
      const answer = (status, body) =>
        new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
      if (path.endsWith("/auth/session")) return answer(200, { csrf_token: "csrf" });
      if (path.endsWith("/tasks")) return answer(201, { task: { id: "t9", revision: 1 } });
      if (path.endsWith("/budget")) limits.push(JSON.parse(init.body).budget_usd_micros);
      if (path.endsWith("/edit") && fail) return answer(422, { error: { code: "refused", message: "refused" } });
      return answer(200, { task: { id: "t9", revision: 1 } });
    },
  });
  const actions = slice.actions({ client, raw: { tasksByProject: {} }, reload: async () => {}, fail() {} });
  const error = await actions.createTask("p1", { ...VALUES, budget: 0.1 }).catch((e) => e);
  fail = false;
  await actions.createTask("p1", { ...VALUES, budget: null, draft: error.draft });
  assert.deepEqual(limits, [100000, null]);
});
