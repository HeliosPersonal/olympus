import test from "node:test";
import assert from "node:assert/strict";
import {
  act,
  createTask,
  profiles,
  seed,
  stages,
  start,
  upgradeDevelopmentSeed,
} from "../src/workflow/engine.js";

test("Demo release evidence belongs to a run, and its observations have plausible times and totals", () => {
  const now = Date.now(),
    w = seed(now),
    ids = new Set();
  for (const task of w.tasks) {
    assert.ok(task.brief && task.criteria);
    assert.ok(w.projects.some((p) => p.id === task.project));
    let time = task.createdAt,
      total = 0;
    for (const entry of task.log) {
      assert.ok(!ids.has(entry.id));
      ids.add(entry.id);
      assert.ok(entry.time >= time && entry.time <= now);
      time = entry.time;
      if (!entry.artifact) continue;
      const artifact = task.steps[entry.node].files.find(
        (a) => a.name === entry.artifact,
      );
      assert.ok(artifact.text.length > 40);
      total += entry.cost;
      for (const input of artifact.inputs)
        assert.ok(
          Object.values(task.steps).some((s) =>
            s.files.some((a) => a.name === input),
          ),
        );
    }
    assert.ok(total <= task.budget);
  }
  assert.ok(
    w.tasks.some((t) => t.log.some((e) => e.artifact && e.attempt > 1)),
    "Portfolio includes rework with a second recorded attempt",
  );
  for (const p of w.projects) {
    assert.ok(p.repository && p.delivery && p.resources.length);
    assert.ok(w.tasks.some((t) => t.project === p.id && t.status === "done"));
    assert.ok(
      w.tasks.some((t) => t.project === p.id && t.status === "backlog"),
    );
  }
});

test("Migration retains customized runs, unrelated projects, audit links and edited budgets", () => {
  const p = {
    id: "overflow",
    name: "Overflow",
    version: 1,
    graph: structuredClone(stages),
    profiles: structuredClone(profiles),
  };
  const pristine = createTask(
    "OVF-128",
    "Розбіжності оцінок у Planning Poker",
    "overflow",
  );
  start(pristine, p);
  act(pristine, "brief", "finish");
  const oldEvent = pristine.log[0].id;
  const edited = createTask("OVF-124", "Стани порожнього списку", "overflow");
  edited.budget = 7;
  start(edited, p);
  act(edited, "brief", "finish");
  const log = structuredClone(edited.log),
    graph = structuredClone(edited.graph);
  const custom = {
    id: "new-project",
    name: "Local scratch",
    version: 1,
    graph: [{ id: "prod", deps: [] }],
    profiles: {},
  };
  const w = {
    projects: [p, structuredClone(custom)],
    tasks: [pristine, edited],
    audit: [{ id: "old-audit" }],
  };
  assert.equal(upgradeDevelopmentSeed(w), true);
  assert.equal(edited.budget, 7);
  assert.deepEqual(edited.log, log);
  assert.deepEqual(edited.graph, graph);
  assert.ok(pristine.log.some((e) => e.id === oldEvent));
  assert.equal(pristine.version, 3);
  assert.deepEqual(w.projects[1], custom);
  assert.deepEqual(w.audit, [{ id: "old-audit" }]);
  assert.ok(w.tasks.every((t) => t.project === "overflow"));
  const migrated = structuredClone(w);
  assert.equal(upgradeDevelopmentSeed(w), false);
  assert.deepEqual(w, migrated);
});
