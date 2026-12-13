import test from "node:test";
import assert from "node:assert/strict";
import { seed, act, start, totals, validate, answer } from "../src/workflow/engine.js";
test("Parallel join and production approval", () => {
  const t = seed().tasks[0];
  act(t, "build", "finish");
  assert.equal(t.steps.review.state, "waiting");
  act(t, "test", "finish");
  act(t, "review", "finish");
  act(t, "stage", "finish");
  assert.equal(t.status, "approval");
  act(t, "prod", "finish");
  assert.equal(t.status, "approval");
  act(t, "prod", "approve");
  assert.equal(t.status, "done");
});
test("Crash, retry and Oracle rework preserve previous artifacts and usage", () => {
  const t = seed().tasks[1],
    cost = totals(t).cost;
  act(t, "build", "retry");
  act(t, "build", "finish");
  assert.equal(t.steps.build.files[1].parent, "build-r1");
  act(t, "test", "finish");
  act(t, "review", "rework");
  assert.equal(t.steps.test.state, "done");
  assert.equal(t.steps.build.attempt, 3);
  assert.equal(t.steps.review.files.length, 1);
  assert.ok(totals(t).cost > cost);
});
test("Budget and clarification pause without losing progress", () => {
  const t = seed().tasks[0];
  act(t, "build", "question");
  answer(t, "build", "Use median");
  assert.equal(t.steps.build.state, "active");
  t.budget = 0.001;
  act(t, "build", "finish");
  assert.equal(t.status, "blocked");
  t.budget = 1;
  act(t, "build", "retry");
  act(t, "build", "finish");
  assert.equal(t.steps.build.state, "done");
});
test("Immutable execution configuration and invalid graph rejection", () => {
  const d = seed(),
    p = d.projects[0],
    t = d.tasks[4];
  start(t, p);
  p.profiles.dev.model = "Haiku";
  p.graph[0].deps = ["prod"];
  assert.notEqual(t.profiles.dev.model, p.profiles.dev.model);
  assert.throws(() => validate(p.graph));
  assert.deepEqual(t.graph[0].deps, []);
});
test("Recurring critical signals produce one trace-linked fix without an open client", async (t) => {
  const { portalApi } = await import("../src/server/portal-api.js"),
    { DatabaseSync } = await import("node:sqlite"),
    { mkdtempSync, rmSync } = await import("node:fs"),
    { tmpdir } = await import("node:os");
  const dir = mkdtempSync(tmpdir() + "/flux-");
  let close;
  t.mock.timers.enable({ apis: ["Date", "setInterval"], now: 0 });
  portalApi({ FLUX_DATA_DIR: dir }, (fn) => (close = fn));
  const db = new DatabaseSync(dir + "/workspace.sqlite");
  try {
    db.prepare("INSERT INTO workspaces VALUES(?,0,?)").run(
      "example",
      JSON.stringify(seed()),
    );
    for (let i = 0; i < 24; i++) t.mock.timers.tick(15000);
    const data = JSON.parse(
        db.prepare("SELECT data FROM workspaces").get().data,
      ),
      fixes = data.tasks.filter((x) => x.id.startsWith("FIX-") && x.incident);
    assert.equal(fixes.length, 3);
    assert.equal(new Set(fixes.map((t) => t.incident)).size, 3);
    for (const fix of fixes) {
      assert.equal(fix.status, "backlog");
      assert.match(fix.brief, /trace_id [a-f0-9]{32}/);
    }
    assert.equal(data.audit.filter(e=>e.actor==="Triage agent"&&fixes.some(t=>t.incident===e.incident)).length, 9);
  } finally {
    db.close();
    close();
    rmSync(dir, { recursive: true, force: true });
  }
});
test("A production approval can coexist with incoming monitoring changes", async () => {
  const { reconcile } = await import("../src/workflow/reconcile.js");
  const base = seed(),
    user = structuredClone(base),
    remote = structuredClone(base);
  act(user.tasks[2], "prod", "approve");
  remote.tasks.unshift({ id: "FIX-monitor" });
  remote.projects[0].incidents = [{ id: "incident" }];
  const merged = reconcile(base, user, remote);
  assert.equal(
    merged.tasks.find((t) => t.id === user.tasks[2].id).status,
    "done",
  );
  assert.ok(merged.tasks.some((t) => t.id === "FIX-monitor"));
  assert.deepEqual(merged.projects[0].incidents, remote.projects[0].incidents);
});
test("An uncorroborated hypothesis cannot produce a fix", async () => {
  const { initial, triage } = await import("../src/operations/incidents.js");
  const d = seed(),
    p = d.projects[0],
    inc = initial(p.id)[0];
  triage(inc, d, p);
  inc.diagnostic.value = 0;
  assert.equal(triage(inc, d, p), false);
  assert.equal(inc.verified, undefined);
  assert.equal(inc.task, undefined);
});
test("Executor bindings survive checkpoints and record per-block overrides", () => {
  const d = seed(),
    p = d.projects[0],
    t = d.tasks[4];
  p.profiles.dev = { ...p.profiles.dev, runner: "codex", model: "test-codex" };
  Object.assign(
    p.graph.find((n) => n.id === "test"),
    { runner: "custom", adapter: "test-adapter", model: "qa-model" },
  );
  start(t, p);
  p.profiles.dev.runner = "claude";
  act(t, "brief", "finish");
  act(t, "build", "fail");
  act(t, "build", "retry");
  act(t, "build", "finish");
  act(t, "test", "finish");
  assert.deepEqual(
    t.log
      .filter((e) => e.node === "build" && e.tokens)
      .map((e) => [e.runner, e.model]),
    [
      ["codex", "test-codex"],
      ["codex", "test-codex"],
    ],
  );
  assert.equal(
    t.log.find((e) => e.node === "test" && e.tokens).adapter,
    "test-adapter",
  );
});

test("Production-only application workflows wait for explicit approval after review", async () => {
  const { applicationGraph } = await import("../src/workflow/engine.js");
  const { environmentsFor } = await import("../src/operations/operations-data.js");
  const project = seed().projects[0];
  project.targets = { production: "simple-production" };
  project.graph = applicationGraph(project.targets);
  assert.deepEqual(environmentsFor(project), ["production"]);
  const task = seed().tasks[4];
  start(task, project);
  for (const step of ["brief", "build", "test", "review"]) act(task, step, "finish");
  assert.equal(task.steps.stage, undefined);
  assert.equal(task.steps.prod.state, "approval");
  act(task, "prod", "finish");
  assert.equal(task.status, "approval");
  act(task, "prod", "approve");
  assert.equal(task.status, "done");
});

test("Per-project deployment order supports staging-only and additional targets without altering active runs", async () => {
  const { configureDeployment, deploymentStep } = await import("../src/deployment/targets.js");
  const {projects, tasks} = seed(), project = projects[0], inProgress = structuredClone(tasks[0]);
  const targets = {staging: "apps-staging", production: "apps-production", preview: "overflow-preview"};
  project.graph = configureDeployment(project, targets, ["staging"]);
  const task = tasks[4];
  start(task, project);
  for (const step of ["brief", "build", "test", "review", "stage"]) act(task, step, "finish");
  assert.equal(task.status, "done");
  assert.equal(task.steps.prod, undefined);
  assert.equal(deploymentStep(task.graph, "production"), null);
  project.graph = configureDeployment(project, targets, ["preview", "production", "staging"]);
  validate(project.graph);
  const releases = project.graph.filter(n => n.environment);
  assert.deepEqual(releases.map(n => n.environment), ["preview", "production", "staging"]);
  assert.deepEqual(releases[1].deps, [releases[0].id]);
  assert.equal(releases[1].agent, "human");
  assert.deepEqual(tasks[0], inProgress);
  const helios = configureDeployment(projects[2], targets, ["staging", "production"]);
  validate(helios);
  assert.equal(deploymentStep(helios, "staging"), "deploy:staging");
  assert.equal(helios.find(n => n.id === "stage").name, "Saved plan");
});
