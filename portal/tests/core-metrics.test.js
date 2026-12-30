import test from "node:test";
import assert from "node:assert/strict";
import { summarize } from "../src/data/core/metrics.js";

const attempt = (n, over = {}) => ({
  attempt_id: "a" + n,
  run_id: "r1",
  task_id: "t1",
  node_key: "build",
  role: "developer",
  model: "model-a",
  attempt_no: 1,
  started_at: "2026-03-01T10:00:00Z",
  finished_at: "2026-03-01T10:01:00Z",
  input_tokens: 100,
  output_tokens: 50,
  estimate_usd_micros: 250000,
  ...over,
});

test("totals add what was recorded and count what was not", () => {
  const { total, roles, runs } = summarize([
    attempt(1),
    attempt(2, { attempt_no: 2 }),
    attempt(3, { task_id: "t2", role: null, model: null, input_tokens: null, output_tokens: null, estimate_usd_micros: null }),
  ]);
  assert.deepEqual(total, { attempts: 3, retries: 1, seconds: 180, cost: 0.5, unknownCost: 1, tokens: 300, unknownTokens: 1 });
  assert.equal(roles.length, 2);
  assert.deepEqual([roles[0].role, roles[0].model, roles[0].cost], ["developer", "model-a", 0.5]);
  assert.equal(roles[1].unknownCost, 1);
  assert.deepEqual(runs.map((r) => [r.taskId, r.attempts]), [["t1", 2], ["t2", 1]]);
});

test("nothing recorded is empty", () => {
  const { total, roles, runs } = summarize([]);
  assert.equal(total.attempts, 0);
  assert.deepEqual([roles, runs], [[], []]);
});
